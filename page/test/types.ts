// Checked by `tsc` (npm run typecheck), never run. Each @ts-expect-error line
// fails the build if the line below it stops being an error.

import { createClient } from "../src/client";
import { useControl } from "../src/control";
import {
  createHooks,
  type AnyParam,
  type ParamInfo,
  type BoolParam,
  type ChoiceParam,
  type ContinuousParam,
  type UseCommandResult,
  type UseLiveValueResult,
  type UseParamResult,
  type UseRemapResult,
  type UseValueResult,
} from "../src/hooks";
import { memoryTransport } from "../src/transport";
import { PARAMS, type Params } from "./generated/params";

interface Events {
  clipWarning: { channel: number; peakDb: number };
}
interface Commands {
  getOrder: { args: number; returns: { id: number; total: number } };
  rename: { args: { name: string }; returns: boolean };
  ping: { args: void; returns: null };
}
interface Values {
  label: string;
  view: { zoom: number; tab: "main" | "fx" };
  readonly level: [number, number];
  readonly clipped: boolean;
}

const { useParam, useRemap, useValue, useEvent, useCommand } = createHooks<
  Params,
  Events,
  Commands,
  Values,
  "sustain" | "soft"
>(createClient(memoryTransport().page), PARAMS);

type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
function assertType<_T extends true>(): void {}

export function typeChecks(): void {
  // Each result is typed by its parameter's kind.
  const gain = useParam("gain");
  assertType<Equal<typeof gain, ContinuousParam>>();
  // @ts-expect-error a continuous parameter has no `on`
  void gain.on;
  const bypass = useParam("bypass");
  assertType<Equal<typeof bypass, BoolParam>>();
  assertType<Equal<typeof bypass.on, boolean>>();
  const mode = useParam("mode");
  assertType<Equal<typeof mode, ChoiceParam<"Clean" | "Warm">>>();
  assertType<Equal<typeof mode.choice, "Clean" | "Warm">>();
  mode.setChoice("Warm");
  // @ts-expect-error a label the choice doesn't have
  mode.setChoice("Hot");
  // A map entry of no fixed kind gives every kind, to narrow by `kind`.
  assertType<Equal<UseParamResult<ParamInfo>, AnyParam>>();
  const any: AnyParam = mode;
  if (any.kind === "choice") any.setChoice("Warm");

  // Every kind's result takes useControl.
  useControl(gain);
  useControl(bypass);
  useControl(mode, { drag: "horizontal" });
  // @ts-expect-error an axis useControl doesn't know
  useControl(gain, { drag: "diagonal" });

  // @ts-expect-error typo'd parameter id
  useParam("gian");
  // @ts-expect-error an event name is not a parameter id
  useParam("clipWarning");
  // @ts-expect-error a value's key is not a parameter id
  useParam("label");

  const sustain = useRemap("sustain");
  assertType<Equal<typeof sustain, UseRemapResult>>();
  assertType<Equal<typeof sustain.controller, string | undefined>>();
  sustain.setReversed(true);
  // @ts-expect-error typo'd remap key
  useRemap("sustian");
  // @ts-expect-error a parameter id is not a remap's key
  useRemap("gain");
  // @ts-expect-error a remap's key is not a parameter id
  useParam("sustain");

  const label = useValue("label");
  assertType<Equal<typeof label, UseValueResult<string>>>();
  assertType<Equal<typeof label.value, string | undefined>>();
  label.set("Lead");
  // @ts-expect-error a value of another type
  label.set(1);
  const view = useValue("view");
  view.set({ zoom: 2, tab: "fx" });
  // @ts-expect-error a field the value's type does not have
  view.set({ zoom: 2, tab: "fx", extra: true });
  // A value that the processor writes has no `set`.
  const level = useValue("level");
  assertType<Equal<typeof level, UseLiveValueResult<[number, number]>>>();
  // @ts-expect-error the page can't set it
  level.set([0, 0]);
  // @ts-expect-error nor one whose type is a union, as a bool's is
  useValue("clipped").set(false);
  // A key that may be either kind's is read and never set.
  const either = useValue("label" as "label" | "level");
  assertType<Equal<typeof either, UseLiveValueResult<string | [number, number]>>>();
  // @ts-expect-error it may be one that the page can't set
  either.set("Lead");
  // @ts-expect-error typo'd value key
  useValue("lable");
  // @ts-expect-error a parameter id is not a value's key
  useValue("gain");

  useEvent("clipWarning", (payload) => assertType<Equal<typeof payload, { channel: number; peakDb: number }>>());
  // @ts-expect-error typo'd event name
  useEvent("clipWarnin", () => {});
  // @ts-expect-error handler expects the wrong payload type
  useEvent("clipWarning", (payload: string) => void payload);

  const order = useCommand("getOrder");
  assertType<Equal<typeof order, UseCommandResult<number, { id: number; total: number }>>>();
  void order.run(1);
  // @ts-expect-error wrong argument type
  void order.run("1");
  // @ts-expect-error missing argument
  void order.run();
  // @ts-expect-error unknown command
  useCommand("getOrdr");

  const ping = useCommand("ping");
  void ping.run();
  assertType<Equal<Awaited<ReturnType<typeof ping.run>>, null>>();
  // @ts-expect-error a command with void args takes none
  void ping.run(1);

  const rename = useCommand("rename");
  void rename.run({ name: "x" });
  // @ts-expect-error wrong args shape
  void rename.run({ title: "x" });
  assertType<Equal<Awaited<ReturnType<typeof rename.run>>, boolean>>();
}

// A component that is generic over its value's key reads the value, and sets it
// where every key that it takes may be set.
export function read<K extends keyof Values>(key: K): Values[K] | undefined {
  const result = useValue(key);
  // @ts-expect-error it may be one that the page can't set
  void result.set;
  return result.value;
}
export function write<K extends "label" | "view">(key: K, value: Values[K]): Values[K] | undefined {
  const result = useValue(key);
  result.set(value);
  return result.value;
}

// @ts-expect-error a command map entry must be { args, returns }
createHooks<Params, Events, { bad: string }, Values>(createClient(memoryTransport().page), PARAMS);
// @ts-expect-error the parameter map is not optional
createHooks(createClient(memoryTransport().page));

// A page that names no events, commands, values or remaps passes the map
// alone, and a name passed to their hooks is still an error.
export function noEventsCommandsOrValues(): void {
  const bare = createHooks(createClient(memoryTransport().page), PARAMS);
  bare.useParam("gain");
  // @ts-expect-error the page names no commands
  bare.useCommand("save");
  // @ts-expect-error the page names no events
  bare.useEvent("clipWarnin", () => {});
  // @ts-expect-error the page names no values
  bare.useValue("lable");
  // @ts-expect-error the page names no remaps
  bare.useRemap("sustain");
}
// @ts-expect-error a parameter map's entry names the parameter's kind
createHooks(createClient(memoryTransport().page), { gain: { name: "Gain" } });
// A page with no events, commands or values passes the map alone.
assertType<Equal<ReturnType<typeof createHooks<Params>>["useParam"], typeof useParam>>();
