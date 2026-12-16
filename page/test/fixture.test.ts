// The protocol messages the native side's own test (crates/bridge/tests/
// fixtures_messages.rs) decodes and re-encodes, driven through the real
// client: what the page sends is exactly the fixture's, and what the native
// side sends has the effect each message names.

import { describe, expect, test } from "vitest";

import messages from "../../crates/bridge/tests/fixtures/messages.json";
import { createClient } from "../src/client";
import { PROTOCOL_VERSION, type NativeMessage, type PageMessage } from "../src/generated/protocol";
import { memoryTransport } from "../src/transport";

interface Fixture {
  page: { name: string; message: PageMessage }[];
  native: { name: string; message: NativeMessage }[];
  nativeLimits: { name: string; message: NativeMessage }[];
}

const fixture = messages as unknown as Fixture;

describe("the shared message fixture", () => {
  test("the page sends exactly the messages the fixture lists", () => {
    const t = memoryTransport();
    const client = createClient(t.page);
    const bound = client.bindParam("gain", () => {});
    const label = client.bindValue("label", () => {});
    const sustain = client.bindRemap("sustain", () => {});
    const presets = client.bindPresets(() => {});
    for (const { message } of fixture.page) {
      switch (message.type) {
        case "ready":
          // Sent by createClient, which sent it first.
          break;
        case "gestureBegin":
          bound.gestureBegin();
          break;
        case "set":
          bound.set(message.normalized);
          break;
        case "gestureEnd":
          bound.gestureEnd();
          break;
        case "step":
          bound.step(message.steps);
          break;
        case "reset":
          bound.reset();
          break;
        case "enter":
          bound.enter(message.text);
          break;
        case "invoke":
          client.invoke(message.command, message.args).catch(() => {});
          break;
        case "setValue":
          expect(message.key).toBe("label");
          label.set(message.value);
          break;
        case "learn":
          bound.learn();
          break;
        case "forget":
          bound.forget();
          break;
        case "cancelLearn":
          bound.cancelLearn();
          break;
        case "menu":
          bound.menu(message.x, message.y, message.items, () => {});
          break;
        case "listMenu":
          bound.listMenu(() => {});
          break;
        case "choose":
          bound.choose(message.item);
          break;
        case "learnRemap":
          sustain.learn();
          break;
        case "forgetRemap":
          sustain.forget();
          break;
        case "cancelLearnRemap":
          sustain.cancelLearn();
          break;
        case "reverseRemap":
          sustain.reverse(message.reversed);
          break;
        case "loadPreset":
          presets.load(message.preset).catch(() => {});
          break;
        case "savePreset":
          presets.save(message.name).catch(() => {});
          break;
        case "renamePreset":
          presets.rename(message.name, message.to).catch(() => {});
          break;
        case "deletePreset":
          presets.remove(message.name).catch(() => {});
          break;
        default: {
          const unhandled: never = message;
          void unhandled;
        }
      }
    }
    // The writes and calls waited for the snapshot; it releases them in order.
    expect(t.native.received).toEqual([{ type: "ready", protocol: PROTOCOL_VERSION }]);
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [], values: [] });
    client.dispose();
    // What crosses a transport is JSON text: compare what it would carry.
    expect(JSON.parse(JSON.stringify(t.native.received))).toEqual(fixture.page.map((e) => e.message));
    expect(fixture.page[0]?.message).toEqual({ type: "ready", protocol: PROTOCOL_VERSION });
  });

  test("every native message in the fixture does what it says", async () => {
    const t = memoryTransport();
    const client = createClient(t.page);
    const states: unknown[] = [];
    const values: unknown[] = [];
    const events: unknown[] = [];
    const remaps: unknown[] = [];
    const gain = client.bindParam("gain", (state) => states.push(state));
    // A menu, and two lists of a menu's items, for the fixture's answers.
    const chosen: string[] = [];
    const copy = { kind: "item", id: "copy", text: "Copy value", enabled: true, checked: false } as const;
    gain.menu(1, 1, [copy], (item) => chosen.push(item));
    const lists: unknown[] = [];
    gain.listMenu((items) => lists.push(items));
    gain.listMenu((items) => lists.push(items));
    client.bindValue("label", (value) => values.push(value));
    client.onEvent("learned", (payload) => events.push(payload));
    client.bindRemap("sustain", (state) => remaps.push(state));
    const presets: unknown[] = [];
    client.bindPresets((state) => presets.push(state));
    const calls = [1, 2, 3].map((n) => client.invoke(`command${n}`, null).then(
      (value) => ({ ok: value }),
      (error: Error) => ({ err: error.message }),
    ));
    const failures: Error[] = [];
    client.onFailure((failure) => failures.push(failure));

    const seen = new Set<string>();
    for (const { name, message } of fixture.native) {
      seen.add(message.type);
      t.native.send(JSON.parse(JSON.stringify(message)));
      switch (message.type) {
        case "snapshot":
          if (name === "snapshot with no remaps") {
            expect(remaps).toHaveLength(1);
            break;
          }
          expect(remaps).toEqual([message.remaps?.[0]]);
          expect(client.bindRemap("soft", () => {}).current()).toEqual(message.remaps?.[1]);
          expect(client.bindParam("mode", () => {}).current()).toEqual(message.params[1]);
          expect(client.bindValue("sample", () => {}).current()).toBe(null);
          expect(values).toEqual([message.values[0]?.value]);
          expect(presets).toEqual([message.presets]);
          break;
        case "param":
          expect(states.at(-1)).toEqual(message.state);
          break;
        case "value":
          expect(values.at(-1)).toEqual(message.state.value);
          break;
        case "remap":
          expect(remaps.at(-1)).toEqual(message.state);
          break;
        case "event":
          expect(events.at(-1)).toEqual(message.payload);
          break;
        case "reject":
          expect(failures).toHaveLength(1);
          expect(failures[0]?.message).toContain(`${message.protocol}`);
          expect(failures[0]?.message).toContain(message.message);
          break;
        case "reply":
          break;
        case "menuChosen":
          expect(chosen).toEqual([message.item]);
          break;
        case "menuItems":
          expect(lists.at(-1)).toEqual(message.items);
          break;
        case "presets":
          expect(presets.at(-1)).toEqual(message.state);
          break;
        case "channel":
        case "channelEnd":
          // A channel that the page didn't open takes nothing, and the client
          // goes on.
          expect(failures).toHaveLength(0);
          break;
        default: {
          const unhandled: never = message;
          void unhandled;
        }
      }
    }
    // The three replies in the fixture settle the three calls, in order.
    expect(await Promise.all(calls)).toEqual([{ ok: { renamed: true } }, { ok: null }, { err: "no such command" }]);
    expect([...seen].sort()).toEqual([
      "channel",
      "channelEnd",
      "event",
      "menuChosen",
      "menuItems",
      "param",
      "presets",
      "reject",
      "remap",
      "reply",
      "snapshot",
      "value",
    ]);
  });

  test("the widest numbers the native side writes are read as it wrote them", () => {
    // The client is no stricter than the Rust decoder: a u32 reaches its
    // largest value, and a position both of its ends.
    expect(fixture.nativeLimits.length).toBeGreaterThan(0);
    for (const { name, message } of fixture.nativeLimits) {
      const t = memoryTransport();
      const client = createClient(t.page);
      t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [], values: [] });
      const states: unknown[] = [];
      client.bindParam("gain", (state) => states.push(state));
      t.native.send(JSON.parse(JSON.stringify(message)));
      switch (message.type) {
        case "snapshot":
          // Of another version: a mismatch that names it, not a malformed message.
          expect(client.failure()?.message, name).toContain(`protocol mismatch: native side speaks ${message.protocol},`);
          break;
        case "param":
          expect(client.failure(), name).toBeUndefined();
          expect(states, name).toEqual([message.state]);
          break;
        default:
          // A reply to a call never made is ignored.
          expect(client.failure(), name).toBeUndefined();
      }
      client.dispose();
    }
  });
});
