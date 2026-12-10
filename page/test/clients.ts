// The clients that the client's and the channel's tests make, and a catch
// for the errors that the client throws again from a microtask.

import { createClient } from "../src/client";
import { PROTOCOL_VERSION } from "../src/generated/protocol";
import { memoryTransport } from "../src/transport";

/** A client over a memory transport, before the native side has answered. */
export function setup() {
  const t = memoryTransport();
  const client = createClient(t.page);
  return { t, client };
}

/** A client whose native side has answered, as when it was listening
    already. */
export function answeredSetup() {
  const made = setup();
  made.t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [], values: [] });
  return made;
}

type Process = {
  on(event: string, handler: (error: unknown) => void): void;
  off(event: string, handler: (error: unknown) => void): void;
};

/** Collects the errors that Node reports as uncaught, as a handler's error
    that the client throws again from a microtask is, until `stop` is
    called. */
export function catchUncaught(): { errors: unknown[]; stop(): void } {
  const errors: unknown[] = [];
  const onError = (error: unknown) => errors.push(error);
  const process = (globalThis as unknown as { process: Process }).process;
  process.on("uncaughtException", onError);
  return { errors, stop: () => process.off("uncaughtException", onError) };
}
