import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import {
  position,
  type BoundParam,
  type BoundPresets,
  type BoundRemap,
  type BoundValue,
  type Client,
} from "./client";
import type {
  LearnState,
  ParamState,
  PresetEntry,
  PresetRef,
  PresetsState,
  RemapState,
} from "./generated/protocol";
import { fromProtocol, toProtocol, type ParamMenuItem } from "./menu";
import type { WebViewGlobals } from "./transport";
import { windowClient } from "./window";

/** One command's shape: the single value sent as `args` and the value returned.
    Use `void` for a command that takes no arguments, and `returns: null` for
    one that returns nothing: the native side always sends a value, so such a
    command resolves `null`. */
export interface CommandSpec {
  args: unknown;
  returns: unknown;
}

/** Every entry of a command map must be a CommandSpec. A mapped type rather
    than `Record<string, CommandSpec>`, because an interface has no index
    signature and would not satisfy the Record. */
export type CommandMap<C> = { [K in keyof C]: CommandSpec };

type RunArgs<A> = [A] extends [void] ? [] : [args: A];

/** What the hooks read of one parameter's entry in the generated parameter
    map (`hapto_bridge::param_map`). */
export interface ParamInfo {
  readonly name: string;
  readonly kind: "continuous" | "bool" | "choice";
  /** A choice's labels, in order. */
  readonly labels?: readonly string[];
}

/** Every entry of a parameter map must be a ParamInfo. A mapped type rather
    than `Record<string, ParamInfo>`, because an interface has no index
    signature and would not satisfy the Record. */
export type ParamMap<P> = { [K in keyof P]: ParamInfo };

/** A map with no keys, which `createHooks` takes for a page's events,
    commands or values when it names none, so that any name passed to their
    hooks is a compile error. */
export type Empty = Record<never, never>;

/** What `useParam` returns for a parameter of every kind. */
export interface UseParamBase {
  /** The parameter's key. */
  id: string;
  /** The parameter's name, from the map. */
  name: string;
  /** Normalized position, 0 to 1. During a drag it is the dragged value,
      until a `step`, a `reset` or an `enter` inside the drag. */
  value: number;
  /** The native side's text for the parameter ("-6.0 dB"); "" before the snapshot. */
  text: string;
  /** Opens a gesture (pointerdown). */
  onDragStart: () => void;
  /** Sets the position during a gesture, limited to 0 to 1. A non-finite
      position is ignored. The same function as `setValue`: the gesture is
      `onDragStart`'s and `onDragEnd`'s. */
  onDrag: (normalized: number) => void;
  /** Closes the gesture (pointerup, pointercancel). The value becomes what the
      native side sent during the drag, then its answer to the end: the store. */
  onDragEnd: () => void;
  /** A one-shot set outside a drag, and the same function as `onDrag`, so
      during a drag it joins the drag. The native side opens a gesture around
      a set outside one. Shows the given position, limited to 0 to 1, until
      the native side's answer arrives. A non-finite position is ignored. */
  setValue: (normalized: number) => void;
  /** Moves the parameter by `steps` of its own step, up when positive, as
      `Kind::step_by` in `hapto-params` steps it. A count that is not a whole
      number is ignored. Inside a drag the step joins the drag's gesture.
      `value` and `text` then show the native side's answer, because only
      the native side has the new value, and the next `onDrag` shows the
      dragged position again. `reset` and `enter` do the same. */
  step: (steps: number) => void;
  /** Sets the parameter to the default that its declaration gives. */
  reset: () => void;
  /** Sets the parameter from text that a user typed, read as
      `ParamDecl::parse_real` in `hapto-params` reads it: "-6 dB", "-6", a
      choice's label, or "on" or "off", or what the declaration's own parse
      reads, such as "1.5 kHz". Text that it can't read changes nothing, and
      `text` then shows the value as it was. */
  enter: (text: string) => void;
  /** The parameter's MIDI learn, as the plugin reports it: "armed" while
      learn waits for a controller to drive the parameter, "learned" while
      one drives it, "unavailable" where learn can't drive it, in a plugin
      with learn off or for a parameter declared without learn, and "off"
      otherwise. It is "off" before the snapshot. */
  learn: LearnState;
  /** The name in English of the controller that drives the parameter, such
      as "CC 20 on channel 2". It is always set while `learn` is "learned",
      and it is undefined while no controller drives the parameter. While
      `learn` is "armed", it names the controller that drives the parameter
      until learn takes another. */
  controller: string | undefined;
  /** Arms the plugin's MIDI learn on the parameter, so the next controller
      that reaches the plugin drives it. `learn` shows "armed" once the
      native side answers. Where learn can't drive the parameter it
      changes nothing. */
  learnController: () => void;
  /** Forgets the controller that drives the parameter, and stops learn
      waiting for one. */
  forgetController: () => void;
  /** Stops learn waiting for a controller on the parameter, which keeps the
      one that drives it. Learn that waits on another parameter or a remap
      goes on waiting. It also works as an effect's cleanup. */
  cancelLearning: () => void;
  /** Pops the parameter's menu up at `x`, `y`, in CSS pixels from the
      page's top left corner, as a right-click on `useControl`'s element
      does. It is the host's menu where the host offers one, with the
      host's own items first, and the system's elsewhere. Learn and Forget
      come next where learn can drive the parameter, then the page's own
      `items`.
      The `action` of the item that the user chose runs once the menu
      closes. If the page opens another menu of the parameter before the
      user chooses, only the newer menu's actions run. */
  openMenu: (x: number, y: number, items?: readonly ParamMenuItem[]) => void;
  /** Returns the items of the parameter's menu besides the page's own, for
      a page that draws its own menu: Learn and Forget where learn can drive
      the parameter, after the host's own items where the host offers a
      menu. Calling an item's `action` runs that item. It resolves with none
      once the client has failed. */
  listMenu: () => Promise<ParamMenuItem[]>;
  /** Set once the client has failed (protocol mismatch). Writes are then dropped. */
  failure: Error | undefined;
}

/** What `useParam` returns for a continuous or stepped parameter. */
export interface ContinuousParam extends UseParamBase {
  kind: "continuous";
}

/** What `useParam` returns for a bool parameter. */
export interface BoolParam extends UseParamBase {
  kind: "bool";
  /** Whether it is on, from `value`. */
  on: boolean;
  /** Turns it on or off, as `setValue` does. */
  setOn: (on: boolean) => void;
}

/** What `useParam` returns for a choice parameter. */
export interface ChoiceParam<Label extends string = string> extends UseParamBase {
  kind: "choice";
  /** The label chosen, from `value`, rounded as the native side snaps it. */
  choice: Label;
  /** Every label, in order. */
  choices: readonly Label[];
  /** Chooses `label`, as `setValue` does. A label that the choice doesn't
      have is ignored. A method, so that a choice of known labels is still a
      `ChoiceParam` of any labels. */
  setChoice(label: Label): void;
}

/** What `useParam` returns for a parameter of a kind that the map doesn't
    fix: narrow it by `kind`. */
export type AnyParam = ContinuousParam | BoolParam | ChoiceParam;

/** What `useParam` returns for the parameter whose map entry is `P`, typed
    by its kind. */
export type UseParamResult<P> = P extends { kind: "continuous" }
  ? ContinuousParam
  : P extends { kind: "bool" }
    ? BoolParam
    : P extends { kind: "choice"; labels: readonly (infer Label extends string)[] }
      ? ChoiceParam<Label>
      : AnyParam;

/** What `useRemap` returns for one of the plugin's remaps: a controller that
    the plugin reads, such as its sustain pedal, and that the user may replace
    with another one. */
export interface UseRemapResult {
  /** The remap's key. */
  id: string;
  /** The remap's MIDI learn, as the plugin reports it: "armed" while learn
      waits for a controller to play it, "learned" while a controller other
      than its own plays it, "unavailable" in a plugin with learn off, and
      "off" otherwise, as before the snapshot. */
  learn: LearnState;
  /** The name in English of the controller that plays the remap, its own one
      included, such as "CC 64" or "CC 4 on channel 2". It is undefined while
      none does, because another target has the remap's own controller, and
      before the snapshot. While `learn` is "armed", it names the controller
      that plays the remap until learn takes another. */
  controller: string | undefined;
  /** Whether the controller's values are reversed, for a pedal that sends its
      highest value while it's up. */
  reversed: boolean;
  /** Arms the plugin's MIDI learn on the remap, so the next controller that
      reaches the plugin plays it, and does nothing else. `learn` shows
      "armed" once the native side answers. */
  learnController: () => void;
  /** Gives the remap its own controller back, not reversed, and takes that
      controller from whatever keeps it from the remap. It also stops learn
      waiting for one. */
  forgetController: () => void;
  /** Stops learn waiting for a controller on the remap, which keeps the one
      that plays it. Learn that waits on another remap or a parameter goes on
      waiting. It also works as an effect's cleanup. */
  cancelLearning: () => void;
  /** Reverses the controller's values, or stops reversing them. The remap
      stays reversed when it's taught another controller. While no controller
      plays it, this does nothing.

      The plugin reads the change when the controller next moves. So a pedal
      that reads as down when it's reversed stays down until the user presses
      it once, which a page can ask for. */
  setReversed: (reversed: boolean) => void;
  /** Set once the client has failed (protocol mismatch). Writes are then dropped. */
  failure: Error | undefined;
}

/** What `usePresets` returns: the plugin's presets, the one loaded last, and
    what a preset browser does with them. */
export interface UsePresetsResult {
  /** Every preset: the factory presets in the plugin's order, then the
      user's own, sorted by name without regard to case. Empty before the
      snapshot, and for a plugin without presets. */
  presets: readonly PresetEntry[];
  /** The preset loaded last, by its kind and name, or undefined before any.
      A preset that the host's preset menu or MIDI Program Change loads is
      current too. */
  current: PresetRef | undefined;
  /** Whether the current preset's state changed since it loaded. It stays
      true until a preset loads or the user saves one. */
  modified: boolean;
  /** Loads `preset`, one of `presets`. The promise resolves once `presets`,
      `current` and `modified` show the new state. It rejects with a
      `CallError` whose `reason` says why, such as `"notFound"` for a preset
      that isn't there, and whose message says what went wrong. */
  load: (preset: PresetRef) => Promise<void>;
  /** Saves the plugin's state as the user's preset `name`, which becomes
      current. A preset of that name, whatever its case, is replaced. It
      rejects a name that can't be a file's name on every system, such as one
      with a `/` or one that ends with a dot, with the reason `"badName"`. */
  saveAs: (name: string) => Promise<void>;
  /** Renames the user's preset `name` to `to`. It rejects when another
      preset has the name `to`, with the reason `"taken"`. */
  rename: (name: string, to: string) => Promise<void>;
  /** Deletes the user's preset `name`. */
  remove: (name: string) => Promise<void>;
  /** Set once the client has failed (protocol mismatch). Requests then
      reject. */
  failure: Error | undefined;
}

/** What `useValue` returns for a value that the page only reads, because the
    plugin's processor writes it, such as a level. */
export interface UseLiveValueResult<T> {
  /** The value as the plugin holds it, or undefined until the snapshot
      arrives. */
  value: T | undefined;
  /** Set once the client has failed (protocol mismatch). */
  failure: Error | undefined;
}

/** What `useValue` returns for a value that the page reads and writes. After
    `set`, its `value` is the value set, until the native side's answer. */
export interface UseValueResult<T> extends UseLiveValueResult<T> {
  /** Stores `value` as the user's write, which undo records where the
      plugin enrolled the value: the writes between two ticks are one step,
      the latest winning. The native side answers with the value it holds,
      stored or not, which `value` then shows. Once the client has failed, a
      write is dropped. */
  set: (value: T) => void;
}

/** Whether `A` and `B` are one type, down to their `readonly` members. */
type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;

/** `T` with no `readonly` members. */
type Writable<T> = { -readonly [K in keyof T]: T[K] };

/** The keys of the value map `Values` that the page may set, which are those
    that the map doesn't declare `readonly`, as the bindings declare each
    `LiveValue` of the plugin's. */
type WritableKey<Values> = {
  [K in Extract<keyof Values, string>]-?: Same<Pick<Values, K>, Writable<Pick<Values, K>>> extends true ? K : never;
}[Extract<keyof Values, string>];

export interface UseCommandResult<Args, Returns> {
  /** Runs the command. Concurrent calls are fine. The plugin runs it at its
      next tick, after any write that the page sends before then, so a write
      that must follow the command waits for this promise. */
  run: (...args: RunArgs<Args>) => Promise<Returns>;
  /** True while any call is in flight. */
  pending: boolean;
  /** The value of the most recently settled successful call. */
  data: Returns | undefined;
  /** The error of the most recently settled call, cleared by a later success. */
  error: Error | undefined;
}

export interface Hooks<
  Params extends ParamMap<Params>,
  Events,
  Commands extends CommandMap<Commands>,
  Values,
  Remaps extends string = never,
> {
  useParam<K extends Extract<keyof Params, string>>(id: K): UseParamResult<Params[K]>;
  useRemap(key: Remaps): UseRemapResult;
  useValue<K extends WritableKey<Values>>(key: K): UseValueResult<Values[K]>;
  useValue<K extends Extract<keyof Values, string>>(key: K): UseLiveValueResult<Values[K]>;
  useEvent<K extends Extract<keyof Events, string>>(
    name: K,
    handler: (payload: Events[K]) => void,
  ): void;
  useCommand<K extends Extract<keyof Commands, string>>(
    name: K,
  ): UseCommandResult<Commands[K]["args"], Commands[K]["returns"]>;
  usePresets(): UsePresetsResult;
}

/** The presets that `usePresets` shows before the snapshot, and for a plugin
    without presets. */
const NO_PRESETS: PresetsState = { presets: [], modified: false };

const NO_LABELS: readonly string[] = [];

/** What `useParam` shows of a parameter. */
interface Shown {
  value: number;
  text: string;
  learn: LearnState;
  controller: string | undefined;
}

/** What `useParam` shows before the snapshot. */
const NOTHING_SHOWN: Shown = { value: 0, text: "", learn: "off", controller: undefined };

/** Returns what `useParam` shows of the native side's `state`. */
function shownOf({ normalized, text, learn, controller }: ParamState): Shown {
  return { value: normalized, text, learn, controller };
}

/** Returns `next`, or `prev` when the two show the same, so that React skips
    the render. */
function updated(prev: Shown, next: Shown): Shown {
  const same =
    prev.value === next.value &&
    prev.text === next.text &&
    prev.learn === next.learn &&
    prev.controller === next.controller;
  return same ? prev : next;
}

/** What `useRemap` shows of a remap. */
type ShownRemap = Pick<RemapState, "learn" | "controller" | "reversed">;

/** What `useRemap` shows before the snapshot. */
const NO_REMAP_SHOWN: ShownRemap = { learn: "off", reversed: false };

/** Returns `next`, or `prev` when the two show the same, so that React skips
    the render. */
function updatedRemap(prev: ShownRemap, next: ShownRemap): ShownRemap {
  const same =
    prev.learn === next.learn && prev.controller === next.controller && prev.reversed === next.reversed;
  return same ? prev : next;
}

/** The index of a choice's last label, which sits at position 1. It is at
    least 1, as `hapto-params` makes it, so that a position never divides by
    0. */
function lastIndex(labels: readonly string[]): number {
  return Math.max(1, labels.length - 1);
}

/** `x` rounded to the nearest whole number, a tie to the even one, as Rust's
    `round_ties_even` rounds a choice's index. */
function roundHalfEven(x: number): number {
  const below = Math.floor(x);
  const above = x - below;
  if (above !== 0.5) return Math.round(x);
  return below % 2 === 0 ? below : below + 1;
}

/** `base` with the fields that its parameter's kind adds. */
function withKind(
  base: UseParamBase,
  info: ParamInfo,
  setOn: (on: boolean) => void,
  setChoice: (label: string) => void,
): AnyParam {
  switch (info.kind) {
    case "bool":
      return { ...base, kind: "bool", on: base.value >= 0.5, setOn };
    case "choice": {
      const labels = info.labels ?? NO_LABELS;
      const choice = labels[roundHalfEven(base.value * lastIndex(labels))] ?? "";
      return { ...base, kind: "choice", choice, choices: labels, setChoice };
    }
    case "continuous":
      return { ...base, kind: "continuous" };
  }
}

function toError(caught: unknown): Error {
  return caught instanceof Error ? caught : new Error(String(caught));
}

function useFailure(client: Client): Error | undefined {
  const [failure, setFailure] = useState(client.failure());
  useEffect(() => {
    setFailure(client.failure());
    return client.onFailure(setFailure);
  }, [client]);
  return failure;
}

/**
 * Creates `useParam`, `useRemap`, `useValue`, `useEvent`, `useCommand` and
 * `usePresets` for one page, on `client`. A plugin's page imports its hooks from the bindings
 * that `cargo hapto` writes, which call {@link webviewHooks}, so a page calls
 * this only for a client on a transport of its own, such as a test's
 * `memoryTransport`. Call it once at module scope with the parameter map,
 * `PARAMS`, and the types of the page's events, commands, values and remaps.
 * The value map gives each key the type serde writes for the value bound under
 * it, `readonly` for one that the plugin's processor writes, and the remaps
 * are a union of their keys:
 *
 * ```ts
 * export const { useParam, useRemap, useValue, useEvent, useCommand } =
 *   createHooks<Params, Events, Commands, Values, "sustain" | "soft">(createClient(transport), PARAMS);
 * ```
 *
 * A page with no events, commands, values or remaps passes the map alone, and
 * the compiler infers its type:
 *
 * ```ts
 * export const { useParam } = createHooks(createClient(transport), PARAMS);
 * ```
 *
 * `useParam` reads a parameter's name, kind and labels from `PARAMS`, and
 * its result is typed by the kind. The maps are fixed here, so each returned
 * hook has a single type parameter, the id, which the compiler infers from the
 * string literal and checks against a concrete map: a typo'd id is an error. A
 * hook that took the map as its own type parameter would leave it free, and
 * TypeScript would then infer a map containing whatever id was typed, so
 * nothing would ever fail.
 */
export function createHooks<
  Params extends ParamMap<Params>,
  Events = Empty,
  Commands extends CommandMap<Commands> = Empty,
  Values = Empty,
  Remaps extends string = never,
>(client: Client, params: Params): Hooks<Params, Events, Commands, Values, Remaps> {
  return hooksOn<Params, Events, Commands, Values, Remaps>(() => client, params);
}

/**
 * Creates the hooks of a page in a plugin's WebView, typed as
 * {@link createHooks}'s are. Their client is made on `webviewTransport(scope)`
 * the first time a hook runs, so importing them sends nothing and starts no
 * timer. The bindings that `cargo hapto` writes call it with the plugin's
 * parameter map and types:
 *
 * ```ts
 * export const { useParam, useValue, useCommand } = webviewHooks<Params, HAPTO_EMPTY, Commands, Values>(PARAMS);
 * ```
 *
 * The window holds its one client, so every hook that `webviewHooks` makes in
 * the window shares it, and a page that imports its hooks from the bindings
 * calls neither `webviewHooks` nor `webviewTransport` itself. A test of a
 * page's components fakes the window with `mockWebView` from
 * `@hapto/page/mocks`, whose `clearMocks` closes the client.
 */
export function webviewHooks<
  Params extends ParamMap<Params>,
  Events = Empty,
  Commands extends CommandMap<Commands> = Empty,
  Values = Empty,
  Remaps extends string = never,
>(
  params: Params,
  scope: WebViewGlobals = globalThis as WebViewGlobals,
): Hooks<Params, Events, Commands, Values, Remaps> {
  return hooksOn<Params, Events, Commands, Values, Remaps>(() => windowClient(scope).client, params);
}

/** The hooks on the client that `getClient` returns, which it may make on
    its first call. Every hook calls it as it renders, so a WebView's
    transport watches the keyboard from the first render of any hook, and
    not only from a command's first run. Each hook binds again when the
    client it gets differs, as it does after a test's `mockWebView`. */
function hooksOn<
  Params extends ParamMap<Params>,
  Events = Empty,
  Commands extends CommandMap<Commands> = Empty,
  Values = Empty,
  Remaps extends string = never,
>(getClient: () => Client, params: Params): Hooks<Params, Events, Commands, Values, Remaps> {
  function useParam<K extends Extract<keyof Params, string>>(id: K): UseParamResult<Params[K]> {
    const [shown, setShown] = useState<Shown>(NOTHING_SHOWN);
    const draggingRef = useRef(false);
    // Whether the value shown is the drag's own, so a native state waits.
    const holdingRef = useRef(false);
    // The newest native state that arrived while a drag held the value.
    const heldRef = useRef<{ normalized: number; text: string } | undefined>(undefined);
    const boundRef = useRef<BoundParam | null>(null);
    const client = getClient();
    const failure = useFailure(client);

    // Layout effect so the cached state is on screen before first paint.
    useLayoutEffect(() => {
      // The client passes on every state, repeats included.
      const bound = client.bindParam(id, (state) => {
        const shown = shownOf(state);
        if (holdingRef.current) {
          heldRef.current = state;
          setShown((prev) => updated(prev, { ...shown, value: prev.value }));
        } else {
          setShown((prev) => updated(prev, shown));
        }
      });
      boundRef.current = bound;
      const cached = bound.current();
      setShown(cached ? shownOf(cached) : NOTHING_SHOWN);

      return () => {
        // An open gesture would otherwise leave the host recording automation.
        if (draggingRef.current) {
          draggingRef.current = false;
          bound.gestureEnd();
        }
        holdingRef.current = false;
        heldRef.current = undefined;
        bound.dispose();
        boundRef.current = null;
      };
    }, [id, client]);

    const onDragStart = useCallback(() => {
      if (draggingRef.current) return;
      draggingRef.current = true;
      holdingRef.current = true;
      heldRef.current = undefined;
      boundRef.current?.gestureBegin();
    }, []);

    // A drag's set and a one-shot set differ only in the gesture around them.
    const set = useCallback((normalized: number) => {
      const value = position(normalized);
      if (value === undefined) return;
      holdingRef.current = draggingRef.current;
      setShown((prev) => ({ ...prev, value }));
      boundRef.current?.set(value);
    }, []);

    // Shows what arrived during the drag, then sends the end. The native side
    // answers the end with the store, and that answer must land last, even
    // when a synchronous transport delivers it inside gestureEnd(). When
    // nothing has arrived yet, the dragged value stays until the answers do,
    // rather than flashing back to the value from before the drag.
    const onDragEnd = useCallback(() => {
      if (!draggingRef.current) return;
      draggingRef.current = false;
      holdingRef.current = false;
      const held = heldRef.current;
      heldRef.current = undefined;
      if (held) setShown((prev) => ({ ...prev, value: held.normalized, text: held.text }));
      boundRef.current?.gestureEnd();
    }, []);

    // Only the native side has the value after a step, a reset or an entry,
    // so its answer is shown inside a drag too. A state held before the
    // write is older than that answer.
    const release = () => {
      holdingRef.current = false;
      heldRef.current = undefined;
    };
    const step = useCallback((steps: number) => {
      // The client sends no such step, so no answer would follow.
      if (!Number.isInteger(steps)) return;
      release();
      boundRef.current?.step(steps);
    }, []);
    const reset = useCallback(() => {
      release();
      boundRef.current?.reset();
    }, []);
    const enter = useCallback((text: string) => {
      release();
      boundRef.current?.enter(text);
    }, []);
    const learnController = useCallback(() => boundRef.current?.learn(), []);
    const forgetController = useCallback(() => boundRef.current?.forget(), []);
    const cancelLearning = useCallback(() => {
      // Its own binding, because a component's cleanup runs after the hook's
      // has disposed of the hook's binding, or bound another parameter.
      const bound = client.bindParam(id, () => {});
      bound.cancelLearn();
      bound.dispose();
    }, [id, client]);
    const openMenu = useCallback((x: number, y: number, items: readonly ParamMenuItem[] = []) => {
      const actions = new Map<string, () => void>();
      boundRef.current?.menu(x, y, toProtocol(items, actions), (id) => actions.get(id)?.());
    }, []);
    const listMenu = useCallback(
      () =>
        new Promise<ParamMenuItem[]>((resolve) => {
          const bound = boundRef.current;
          if (!bound) resolve([]);
          else bound.listMenu((items) => resolve(fromProtocol(items, (id) => bound.choose(id))));
        }),
      [],
    );

    // A key that the map lacks, as when the plugin declared a parameter after
    // the map was last written, reads as a continuous parameter named by its
    // key, so the page still renders.
    const info: ParamInfo = params[id] ?? { name: id, kind: "continuous" };
    const labels = info.labels ?? NO_LABELS;
    const setOn = useCallback((on: boolean) => set(on ? 1 : 0), [set]);
    const setChoice = useCallback(
      (label: string) => {
        const index = labels.indexOf(label);
        if (index >= 0) set(index / lastIndex(labels));
      },
      [labels, set],
    );

    const base: UseParamBase = {
      id,
      name: info.name,
      value: shown.value,
      text: shown.text,
      onDragStart,
      onDrag: set,
      onDragEnd,
      setValue: set,
      step,
      reset,
      enter,
      learn: shown.learn,
      controller: shown.controller,
      learnController,
      forgetController,
      cancelLearning,
      openMenu,
      listMenu,
      failure,
    };
    // The map's type and the map are one object, so the kind read here is the
    // kind that the result's type was picked by.
    return withKind(base, info, setOn, setChoice) as UseParamResult<Params[K]>;
  }

  function useRemap(key: Remaps): UseRemapResult {
    const [shown, setShown] = useState<ShownRemap>(NO_REMAP_SHOWN);
    const boundRef = useRef<BoundRemap | null>(null);
    const client = getClient();
    const failure = useFailure(client);

    // Layout effect so the cached state is on screen before first paint.
    useLayoutEffect(() => {
      const bound = client.bindRemap(key, (state) => setShown((prev) => updatedRemap(prev, state)));
      boundRef.current = bound;
      setShown(bound.current() ?? NO_REMAP_SHOWN);
      return () => {
        bound.dispose();
        boundRef.current = null;
      };
    }, [key, client]);

    const learnController = useCallback(() => boundRef.current?.learn(), []);
    const forgetController = useCallback(() => boundRef.current?.forget(), []);
    const cancelLearning = useCallback(() => {
      // Its own binding, as in `useParam`.
      const bound = client.bindRemap(key, () => {});
      bound.cancelLearn();
      bound.dispose();
    }, [key, client]);
    const setReversed = useCallback((reversed: boolean) => boundRef.current?.reverse(reversed), []);
    const { learn, controller, reversed } = shown;
    return {
      id: key,
      learn,
      controller,
      reversed,
      learnController,
      forgetController,
      cancelLearning,
      setReversed,
      failure,
    };
  }

  function useValue<K extends Extract<keyof Values, string>>(key: K): UseValueResult<Values[K]> {
    type T = Values[K];
    // Boxed, so a value is never taken for a state updater.
    const [shown, setShown] = useState<{ value: T | undefined }>({ value: undefined });
    const boundRef = useRef<BoundValue | null>(null);
    const client = getClient();
    const failure = useFailure(client);

    // Layout effect so the cached value is on screen before first paint.
    useLayoutEffect(() => {
      // The client passes on every value, repeats included; returning `prev`
      // for the same one lets React skip the render.
      const bound = client.bindValue(key, (value) =>
        setShown((prev) => (prev.value === value ? prev : { value: value as T })),
      );
      boundRef.current = bound;
      setShown({ value: bound.current() as T | undefined });
      return () => {
        bound.dispose();
        boundRef.current = null;
      };
    }, [key, client]);

    const set = useCallback((value: T) => {
      setShown({ value });
      boundRef.current?.set(value);
    }, []);

    // The type hides `set` for a value that the page can't set, and the native
    // side refuses what it sends.
    return { value: shown.value, set, failure };
  }

  function useEvent<K extends Extract<keyof Events, string>>(
    name: K,
    handler: (payload: Events[K]) => void,
  ): void {
    const client = getClient();
    // Read through a ref so a new closure each render does not resubscribe;
    // resubscribing would leave a gap in which an event is dropped. The ref is
    // written in a layout effect, not during render, because a render React
    // discards must not change which handler runs.
    const handlerRef = useRef(handler);
    useLayoutEffect(() => {
      handlerRef.current = handler;
    });
    // A layout effect, so the subscription is live as soon as the tree commits;
    // a passive effect runs later and would miss events sent in between.
    useLayoutEffect(
      () => client.onEvent(name, (payload) => handlerRef.current(payload as Events[K])),
      [name, client],
    );
  }

  function useCommand<K extends Extract<keyof Commands, string>>(
    name: K,
  ): UseCommandResult<Commands[K]["args"], Commands[K]["returns"]> {
    type Args = Commands[K]["args"];
    type Returns = Commands[K]["returns"];
    const client = getClient();
    // Results and the in-flight count are keyed by the command's name, so a
    // change of name starts clean and a late reply to the old name cannot
    // appear as the new one's result.
    const [settled, setSettled] = useState<{ name: string; data?: Returns; error?: Error }>({ name });
    const [inFlight, setInFlight] = useState<Record<string, number>>({});
    const nameRef = useRef<string>(name);
    useLayoutEffect(() => {
      nameRef.current = name;
    }, [name]);

    const run = useCallback(
      async (...args: RunArgs<Args>): Promise<Returns> => {
        // A counter, not a flag: pending holds until the last overlapping call settles.
        const count = (delta: number) =>
          setInFlight((prev) => ({ ...prev, [name]: (prev[name] ?? 0) + delta }));
        count(1);
        try {
          const result = (await client.invoke(name, args[0])) as Returns;
          if (nameRef.current === name) setSettled({ name, data: result });
          return result;
        } catch (caught) {
          const failed = toError(caught);
          if (nameRef.current === name) {
            setSettled((prev) => ({ name, data: prev.name === name ? prev.data : undefined, error: failed }));
          }
          throw failed;
        } finally {
          count(-1);
        }
      },
      [name, client],
    );

    const current = settled.name === name ? settled : undefined;
    const pending = (inFlight[name] ?? 0) > 0;
    const data = current?.data;
    const error = current?.error;
    return { run, pending, data, error };
  }

  function usePresets(): UsePresetsResult {
    const [state, setState] = useState<PresetsState>(NO_PRESETS);
    const client = getClient();
    const failure = useFailure(client);

    // Layout effect so the cached state is on screen before first paint.
    useLayoutEffect(() => {
      const bound = client.bindPresets(setState);
      setState(bound.current() ?? NO_PRESETS);
      return () => bound.dispose();
    }, [client]);

    // Each request on a binding of its own, which takes no state, so a
    // request made in a cleanup, after the hook's binding went, still goes.
    const once = useCallback(
      (send: (bound: BoundPresets) => Promise<void>): Promise<void> => {
        const bound = client.bindPresets(() => {});
        const sent = send(bound);
        bound.dispose();
        return sent;
      },
      [client],
    );
    const load = useCallback((preset: PresetRef) => once((bound) => bound.load(preset)), [once]);
    const saveAs = useCallback((name: string) => once((bound) => bound.save(name)), [once]);
    const rename = useCallback((name: string, to: string) => once((bound) => bound.rename(name, to)), [once]);
    const remove = useCallback((name: string) => once((bound) => bound.remove(name)), [once]);
    const { presets, current, modified } = state;
    return { presets, current, modified, load, saveAs, rename, remove, failure };
  }

  return { useParam, useRemap, useValue, useEvent, useCommand, usePresets };
}
