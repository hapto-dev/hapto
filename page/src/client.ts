// The page's connection to the native side: caches parameter and value state,
// sends writes as protocol messages, and correlates invoke replies.

import { deliverToChannel, endChannel } from "./channel";
import { PROTOCOL_VERSION, type NativeMessage, type ParamState, type ValueState } from "./generated/protocol";
import { heldQueue, type ComputedWrite, type ParamWrite, type ValueWrite } from "./held";
import { nextFreeId } from "./ids";
import { malformed, reasonOf, versionOf } from "./native";
import type { Transport } from "./transport";

export { HELD_BARRIERS, HELD_PER_PARAM } from "./held";

/** One parameter as a control sees it. */
export interface BoundParam {
  gestureBegin(): void;
  /** Sets the position, 0 to 1. Rust snaps it to the parameter's range and
      answers with the parameter's state. A position outside 0 to 1 goes out
      limited to it, since the native side refuses it; a non-finite one is dropped.
      Until the snapshot arrives the write waits, and goes out after it; a
      reject drops it. While it waits, the parameter's later sets replace it
      until a begin, an end, a step, a reset, an enter or a held call comes
      between. */
  set(normalized: number): void;
  gestureEnd(): void;
  /** Moves the parameter by `steps` of its own step, as `Kind::step_by` in
      `hapto-params` steps it. The native side answers it as it answers a
      set. A count that is not a whole number is dropped, and one past a
      32-bit integer goes out limited to it. Until the snapshot arrives it
      waits in order, as a held call does. */
  step(steps: number): void;
  /** Sets the parameter to its default, and waits as `step` does. */
  reset(): void;
  /** Sets the parameter from text that a user typed, which the native side
      reads in the parameter's units, and waits as `step` does. Text that the
      native side can't read changes nothing. */
  enter(text: string): void;
  /** The latest state the native side sent, or undefined before the snapshot. */
  current(): ParamState | undefined;
  /** Stops `onState`. Does not close an open gesture. */
  dispose(): void;
}

/** One value the plugin binds for its page, as a control sees it. */
export interface BoundValue {
  /** Stores `value` as the user's write. The native side stores it when it
      decodes to the value's type, and answers with the value it holds,
      stored or not. Until the snapshot arrives the write waits, and goes out
      after it; a reject drops it. While it waits, the key's later writes
      replace it until a held call comes between. */
  set(value: unknown): void;
  /** The latest value the native side sent, or undefined before the snapshot. */
  current(): unknown;
  /** Stops `onValue`. */
  dispose(): void;
}

export interface Client {
  /** Calls `onState` with every state the native side sends for this
      parameter after the call, an unchanged one included: the native side
      answers every `set` and `gestureEnd`, and that answer is news to a
      control still showing its own value even when the store did not move. */
  bindParam(id: string, onState: (state: ParamState) => void): BoundParam;
  /** Calls `onValue` with every value the native side sends for this key
      after the call, an unchanged one included: the native side answers
      every `setValue`, and that answer is news to a control still showing
      its own value. A value's key is its own, never a parameter's. */
  bindValue(key: string, onValue: (value: unknown) => void): BoundValue;
  /** Runs a native command. Rejects with the native message on `err`, and with
      the failure once the client has failed. Until the snapshot arrives the call
      waits and goes out after it, behind every write made before it; a reject
      fails it with the rest. With `HELD_BARRIERS` calls, steps, resets and
      enters waiting, it rejects at once. */
  invoke(command: string, args: unknown): Promise<unknown>;
  /** Calls `handler` for each native event of that name. Returns its unsubscribe. */
  onEvent(name: string, handler: (payload: unknown) => void): () => void;
  /** Set once the native side speaks another protocol version: it answers a
      `ready` of another version with a `reject` carrying its own version, and
      that fails the client, as does a snapshot of another version from a
      native side that predates `reject`. Set too when a native message is
      not of this protocol's shape, as the native side's own decoder reads it.
      Terminal: the client then drops writes, rejects invokes and ignores
      native messages. */
  failure(): Error | undefined;
  /** Calls `handler` when the client fails (not if it already has). */
  onFailure(handler: (failure: Error) => void): () => void;
  /** Stops listening to the transport and rejects pending invokes. */
  dispose(): void;
}

/** A client that can also be abandoned, which only the window's client is,
    so that a test's `clearMocks` fails none of its commands. */
export interface AbandonableClient extends Client {
  /** Stops listening to the transport, as `dispose` does, and leaves pending
      invokes unsettled, as a page's promises are when its window closes. */
  abandon(): void;
}

interface Pending {
  resolve(value: unknown): void;
  reject(reason: Error): void;
}

/** `normalized` limited to 0 to 1, or undefined when it is not finite. */
export function position(normalized: number): number | undefined {
  return Number.isFinite(normalized) ? Math.min(1, Math.max(0, normalized)) : undefined;
}

// A step count crosses as an `i32`, from the first to the second.
const STEPS_MIN = -0x8000_0000;
const STEPS_MAX = 0x7fff_ffff;

/** `steps` limited to a 32-bit integer, or undefined when it is not a whole
    number. */
function stepCount(steps: number): number | undefined {
  return Number.isInteger(steps) ? Math.min(STEPS_MAX, Math.max(STEPS_MIN, steps)) : undefined;
}

// A throwing subscriber must not stop delivery to the others, nor the transport
// loop; its error still surfaces as an uncaught one.
function isolate(fn: () => void): void {
  try {
    fn();
  } catch (error) {
    queueMicrotask(() => {
      throw error;
    });
  }
}

function add<K, V>(map: Map<K, Set<V>>, key: K, value: V): () => void {
  let set = map.get(key);
  if (!set) map.set(key, (set = new Set()));
  const members = set;
  members.add(value);
  return () => {
    members.delete(value);
    if (members.size === 0 && map.get(key) === members) map.delete(key);
  };
}

function mismatch(native: number, why: string): Error {
  return new Error(`protocol mismatch: native side speaks ${native}, page speaks ${PROTOCOL_VERSION}: ${why}`);
}

// How often `ready` is sent again while the native side has not answered it.
const READY_RETRY_MS = 1000;

/** Subscribes to the transport first, then announces itself, so a snapshot
    sent in answer to `ready` cannot be missed. The native side may not be
    listening yet, so `ready` is sent again every second until a snapshot or a
    reject arrives, the client fails or it is disposed. */
export function createClient(transport: Transport): Client {
  return openClient(transport);
}

/** Creates a client as {@link createClient} does, which can also be
    abandoned. */
export function openClient(transport: Transport): AbandonableClient {
  const cache = new Map<string, ParamState>();
  const paramHandlers = new Map<string, Set<(state: ParamState) => void>>();
  const values = new Map<string, unknown>();
  const valueHandlers = new Map<string, Set<(value: unknown) => void>>();
  const eventHandlers = new Map<string, Set<(payload: unknown) => void>>();
  const failureHandlers = new Set<(failure: Error) => void>();
  const pending = new Map<number, Pending>();
  let nextCall = 0;
  let failed: Error | undefined;
  let disposed = false;
  // True once a snapshot of this protocol version has arrived.
  let ready = false;
  // Before the snapshot answers `ready`, the native side may not be listening,
  // and a page of another protocol version must not reach it at all. So writes
  // and calls wait here and go out, in order, once the snapshot arrives; a
  // reject drops them. `held.ts` says what order and what bound.
  const held = heldQueue();
  // True while `flush` sends. A write or call made then (a state handler can
  // make one, on a transport that delivers replies synchronously) joins what is
  // still held instead of overtaking it.
  let flushing = false;
  let readyTimer: ReturnType<typeof setInterval> | undefined;

  function stopReadyRetry(): void {
    clearInterval(readyTimer);
    readyTimer = undefined;
  }

  // No equality check: a re-sent identical state still reaches the bindings,
  // which deduplicate what they show.
  function store(state: ParamState): void {
    cache.set(state.param, state);
    for (const handler of [...(paramHandlers.get(state.param) ?? [])]) {
      isolate(() => handler(state));
    }
  }

  function storeValue(state: ValueState): void {
    values.set(state.key, state.value);
    for (const handler of [...(valueHandlers.get(state.key) ?? [])]) {
      isolate(() => handler(state.value));
    }
  }

  function rejectAll(reason: Error): void {
    const calls = [...pending.values()];
    pending.clear();
    for (const call of calls) call.reject(reason);
  }

  function fail(reason: Error): void {
    failed = reason;
    stopReadyRetry();
    held.clear();
    rejectAll(reason);
    for (const handler of [...failureHandlers]) isolate(() => handler(reason));
  }

  function onMessage(message: NativeMessage): void {
    if (failed) return;
    // Read as the native side sent it: the transport's type promises a
    // NativeMessage, which only these checks hold it to.
    const received: unknown = message;
    const version = versionOf(received);
    if (version !== undefined && version !== PROTOCOL_VERSION) {
      const why = message.type === "reject" ? (reasonOf(received) ?? "") : "its snapshot is of another version";
      fail(mismatch(version, why));
      return;
    }
    const why = malformed(received);
    if (why !== undefined) {
      fail(new Error(`malformed native message: ${why}`));
      return;
    }
    switch (message.type) {
      case "snapshot":
        stopReadyRetry();
        for (const state of message.params) store(state);
        for (const state of message.values) storeValue(state);
        ready = true;
        flush();
        return;
      case "reject":
        fail(mismatch(message.protocol, message.message));
        return;
      case "param":
        store(message.state);
        return;
      case "value":
        storeValue(message.state);
        return;
      case "reply": {
        // A reply that arrives before the snapshot answers a call of the page
        // that was here before a reload, whose call ids this page counts
        // again, because this page's own calls go out only after its
        // snapshot.
        if (!ready) return;
        const call = pending.get(message.call);
        if (!call) return;
        pending.delete(message.call);
        if (message.result.status === "ok") call.resolve(message.result.value);
        else call.reject(new Error(message.result.message));
        return;
      }
      // A channel's message that arrives before the snapshot belongs to the
      // page that was here before a reload, as a reply then does.
      case "channel":
        if (ready) isolate(() => deliverToChannel(message.channel, message.message));
        return;
      case "channelEnd":
        if (ready) endChannel(message.channel);
        return;
      case "event":
        for (const handler of [...(eventHandlers.get(message.name) ?? [])]) {
          isolate(() => handler(message.payload));
        }
        return;
      default: {
        // A new NativeMessage variant fails the typecheck here until handled.
        const unhandled: never = message;
        void unhandled;
      }
    }
  }

  // Sends what waited for the snapshot, oldest first, until nothing is held. A
  // reject or a dispose inside a send clears what is held, which ends the loop.
  function flush(): void {
    flushing = true;
    try {
      for (let message = held.take(); message; message = held.take()) {
        transport.send(message);
      }
    } finally {
      flushing = false;
    }
  }

  const unlisten = transport.listen(onMessage);
  transport.send({ type: "ready", protocol: PROTOCOL_VERSION });
  if (!ready && !failed) {
    readyTimer = setInterval(
      () => transport.send({ type: "ready", protocol: PROTOCOL_VERSION }),
      READY_RETRY_MS,
    );
  }

  // Stops the client, once, and returns whether this call stopped it.
  function stop(): boolean {
    if (disposed) return false;
    disposed = true;
    held.clear();
    stopReadyRetry();
    unlisten();
    return true;
  }

  function write(message: ParamWrite | ValueWrite | ComputedWrite): void {
    if (failed || disposed) return;
    if (ready && !flushing) transport.send(message);
    else held.write(message);
  }

  return {
    bindParam(id, onState) {
      const remove = add(paramHandlers, id, onState);
      return {
        gestureBegin: () => write({ type: "gestureBegin", param: id }),
        set: (normalized) => {
          const value = position(normalized);
          if (value !== undefined) write({ type: "set", param: id, normalized: value });
        },
        gestureEnd: () => write({ type: "gestureEnd", param: id }),
        step: (count) => {
          const steps = stepCount(count);
          if (steps !== undefined) write({ type: "step", param: id, steps });
        },
        reset: () => write({ type: "reset", param: id }),
        enter: (text) => write({ type: "enter", param: id, text }),
        current: () => cache.get(id),
        dispose: remove,
      };
    },
    bindValue(key, onValue) {
      const remove = add(valueHandlers, key, onValue);
      return {
        set: (value) => write({ type: "setValue", key, value }),
        current: () => values.get(key),
        dispose: remove,
      };
    },
    invoke(command, args) {
      if (failed) return Promise.reject(failed);
      if (disposed) return Promise.reject(new Error("client disposed"));
      const call = nextFreeId(nextCall, (id) => pending.has(id));
      nextCall = call;
      return new Promise((resolve, reject) => {
        const message = { type: "invoke", call, command, args } as const;
        const now = ready && !flushing;
        if (!now && !held.call(message)) {
          reject(new Error("too many calls are waiting for the native side"));
          return;
        }
        // Before the send, since a transport may deliver the reply inside it.
        pending.set(call, { resolve, reject });
        if (now) transport.send(message);
      });
    },
    onEvent: (name, handler) => add(eventHandlers, name, handler),
    failure: () => failed,
    onFailure: (handler) => {
      failureHandlers.add(handler);
      return () => failureHandlers.delete(handler);
    },
    dispose() {
      if (stop()) rejectAll(new Error("client disposed"));
    },
    abandon() {
      if (stop()) pending.clear();
    },
  };
}
