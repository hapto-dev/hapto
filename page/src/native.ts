// What the page reads from the native side. The transport's type says every
// message is a NativeMessage, but nothing checks that at runtime: these checks
// do, so one of another shape fails the client instead of throwing inside it.
// They accept every message the Rust encoder writes, and refuse each one the
// shared fixture lists as refused. They differ from the Rust decoder only on
// forms Rust never writes: an array in place of a struct, or a null in place
// of a field left out, which serde reads, and what `JSON.parse` erases before
// they run, such as a whole number written `1.0` or a key given twice.

import type { NativeMessage, PresetReason } from "./generated/protocol";

/** Each field a message holds, and the check its value must pass. */
type Fields = Record<string, (value: unknown) => boolean>;

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

const isString = (value: unknown): boolean => typeof value === "string";
const anything = (): boolean => true;
/** A u32, as a call id, a channel id and a protocol version are on the
    wire. */
const isU32 = (value: unknown): boolean =>
  typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 0xffff_ffff;
/** A position from 0 to 1, which the native side's type keeps it within. */
const isPosition = (value: unknown): boolean => typeof value === "number" && value >= 0 && value <= 1;
const isBool = (value: unknown): boolean => typeof value === "boolean";
const isLearnState = (value: unknown): boolean =>
  value === "off" || value === "armed" || value === "learned" || value === "unavailable";

/** Why `value` is not an object of exactly `fields`, with any of the
    `optional` ones, or undefined when it is. A field the protocol does not
    name is refused, as the Rust decoder refuses it. */
function mismatch(value: unknown, fields: Fields, optional: Fields = {}): string | undefined {
  if (!isObject(value)) return "not an object";
  const known: Fields = { ...fields, ...optional };
  for (const key of Object.keys(value)) {
    if (!Object.hasOwn(known, key)) return `an unknown field ${JSON.stringify(key)}`;
  }
  for (const [key, check] of Object.entries(known)) {
    const present = Object.hasOwn(value, key);
    if (!present && Object.hasOwn(fields, key)) return `no ${key}`;
    if (present && !check(value[key])) return `a ${key} of another shape`;
  }
  return undefined;
}

const fits =
  (fields: Fields, optional?: Fields) =>
  (value: unknown): boolean =>
    mismatch(value, fields, optional) === undefined;

const isParamState = fits(
  { param: isString, normalized: isPosition, text: isString, learn: isLearnState },
  { controller: isString },
);

const isRemapState = fits(
  { remap: isString, learn: isLearnState, reversed: isBool },
  { controller: isString },
);

/** A menu's item, as the native side writes it: an item's `enabled` and
    `checked` always, though the protocol's type leaves them optional. */
function isMenuItem(value: unknown): boolean {
  if (!isObject(value)) return false;
  switch (value.kind) {
    case "item":
      return fits({ kind: anything, id: isString, text: isString, enabled: isBool, checked: isBool })(value);
    case "separator":
      return fits({ kind: anything })(value);
    case "submenu":
      return fits({ kind: anything, text: isString, items: isMenuItems })(value);
    default:
      return false;
  }
}

const isMenuItems = (value: unknown): boolean => Array.isArray(value) && value.every(isMenuItem);

const isValueState = fits({ key: isString, value: anything });

const isPresetKind = (value: unknown): boolean => value === "factory" || value === "user";

const isPresetRef = fits({ kind: isPresetKind, name: isString });

const isPresetsState = fits(
  {
    presets: (presets) =>
      Array.isArray(presets) && presets.every(fits({ kind: isPresetKind, name: isString }, { category: isString })),
    modified: isBool,
  },
  { current: isPresetRef },
);

const PRESET_REASONS: readonly unknown[] = [
  "noPresets",
  "notFound",
  "badName",
  "taken",
  "noFolder",
  "io",
  "load",
] satisfies readonly PresetReason[];

const isPresetReason = (value: unknown): boolean => PRESET_REASONS.includes(value);

const isCallResult = (value: unknown): boolean =>
  fits({ status: (status) => status === "ok", value: anything })(value) ||
  fits({ status: (status) => status === "err", message: isString }, { reason: isPresetReason })(value);

// Keyed by every type, so a new NativeMessage variant fails the typecheck
// until it is listed.
const SHAPES: Record<NativeMessage["type"], Fields> = {
  snapshot: {
    type: anything,
    protocol: isU32,
    params: (params) => Array.isArray(params) && params.every(isParamState),
    values: (values) => Array.isArray(values) && values.every(isValueState),
  },
  reject: { type: anything, protocol: isU32, message: isString },
  param: { type: anything, state: isParamState },
  remap: { type: anything, state: isRemapState },
  value: { type: anything, state: isValueState },
  reply: { type: anything, call: isU32, result: isCallResult },
  channel: { type: anything, channel: isU32, message: anything },
  channelEnd: { type: anything, channel: isU32 },
  event: { type: anything, name: isString, payload: anything },
  menuChosen: { type: anything, param: isString, item: isString },
  menuItems: { type: anything, param: isString, items: isMenuItems },
  presets: { type: anything, state: isPresetsState },
};

/** The fields that a message of a type may leave out. */
const OPTIONAL: Partial<Record<NativeMessage["type"], Fields>> = {
  snapshot: {
    remaps: (remaps) => Array.isArray(remaps) && remaps.every(isRemapState),
    presets: isPresetsState,
  },
};

/** Why `message` is not a native message of this protocol, or undefined when
    it is one. */
export function malformed(message: unknown): string | undefined {
  if (!isObject(message)) return "not an object";
  const { type } = message;
  if (typeof type !== "string" || !Object.hasOwn(SHAPES, type)) return `an unknown type ${JSON.stringify(type)}`;
  const known = type as NativeMessage["type"];
  const why = mismatch(message, SHAPES[known], OPTIONAL[known]);
  return why === undefined ? undefined : `a ${type} message with ${why}`;
}

/** The version a snapshot or a reject carries, whatever else it holds, so
    that one of another version reads as a mismatch rather than malformed;
    undefined for any other message, or a version that is no u32. */
export function versionOf(message: unknown): number | undefined {
  if (!isObject(message) || (message.type !== "snapshot" && message.type !== "reject")) return undefined;
  return isU32(message.protocol) ? (message.protocol as number) : undefined;
}

/** A reject's reason, when it carries one as text. */
export function reasonOf(message: unknown): string | undefined {
  return isObject(message) && typeof message.message === "string" ? message.message : undefined;
}
