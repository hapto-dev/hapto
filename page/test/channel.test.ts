import { describe, expect, test } from "vitest";

import { Channel, isChannelOpen } from "../src/channel";
import type { memoryTransport } from "../src/transport";
import { answeredSetup, catchUncaught, setup } from "./clients";

/** The call id and the arguments of the last invoke that the page sent, as
    the wire carries them. */
function lastCall(t: ReturnType<typeof memoryTransport>): { call: number; args: unknown } {
  const sent: unknown = JSON.parse(JSON.stringify(t.native.received.at(-1)));
  return sent as { call: number; args: unknown };
}

describe("Channel", () => {
  test("goes into a call's arguments as the text that Tauri's channel serializes as", () => {
    const progress = new Channel<number>();
    expect(JSON.stringify({ progress })).toBe(`{"progress":"__CHANNEL__:${progress.id}"}`);
  });

  test("takes the command's messages in order, before the call resolves", async () => {
    const { t, client } = answeredSetup();
    const seen: number[] = [];
    const progress = new Channel<number>((done) => seen.push(done));
    const settled = client.invoke("load", { progress });
    const { call, args } = lastCall(t);
    expect(args).toEqual({ progress: `__CHANNEL__:${progress.id}` });
    t.native.send({ type: "channel", channel: progress.id, message: 1 });
    t.native.send({ type: "channel", channel: progress.id, message: 2 });
    t.native.send({ type: "reply", call, result: { status: "ok", value: "loaded" } });
    expect(await settled).toBe("loaded");
    expect(seen).toEqual([1, 2]);
  });

  test("stays open after the call until the native side ends it", async () => {
    const { t, client } = answeredSetup();
    const seen: string[] = [];
    const watch = new Channel<string>((file) => seen.push(file));
    const settled = client.invoke("watch", { watch });
    t.native.send({ type: "reply", call: lastCall(t).call, result: { status: "ok", value: null } });
    await settled;
    t.native.send({ type: "channel", channel: watch.id, message: "kick.wav" });
    expect(seen).toEqual(["kick.wav"]);
    t.native.send({ type: "channelEnd", channel: watch.id });
    expect(isChannelOpen(watch.id)).toBe(false);
    t.native.send({ type: "channel", channel: watch.id, message: "snare.wav" });
    expect(seen).toEqual(["kick.wav"]);
  });

  test("a message before the snapshot is an earlier page's, and reaches no channel", () => {
    const { t, client } = setup();
    const seen: unknown[] = [];
    const progress = new Channel((message) => seen.push(message));
    t.native.send({ type: "channel", channel: progress.id, message: 1 });
    t.native.send({ type: "channelEnd", channel: progress.id });
    expect(seen).toEqual([]);
    expect(isChannelOpen(progress.id)).toBe(true);
    expect(client.failure()).toBeUndefined();
  });

  test("a handler that throws neither stops the next message nor fails the client", async () => {
    const { t, client } = answeredSetup();
    const seen: number[] = [];
    const uncaught = catchUncaught();
    const progress = new Channel<number>((done) => {
      seen.push(done);
      if (done === 1) throw new Error("the page's handler broke");
    });
    t.native.send({ type: "channel", channel: progress.id, message: 1 });
    t.native.send({ type: "channel", channel: progress.id, message: 2 });
    await new Promise((resolve) => setTimeout(resolve, 0));
    uncaught.stop();
    expect(seen).toEqual([1, 2]);
    expect(uncaught.errors).toHaveLength(1);
    expect(client.failure()).toBeUndefined();
  });

  test("ids differ among the channels still open", () => {
    const ids = new Set(Array.from({ length: 4 }, () => new Channel().id));
    expect(ids.size).toBe(4);
  });
});
