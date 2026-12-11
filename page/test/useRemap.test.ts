// `useRemap` shows a remap as the plugin reports it, and teaches, forgets and
// reverses it.

import { act, cleanup, renderHook } from "@testing-library/react";
import { useEffect } from "react";
import { afterEach, describe, expect, test } from "vitest";

import { createClient } from "../src/client";
import { PROTOCOL_VERSION, type RemapState } from "../src/generated/protocol";
import { createHooks, type Empty } from "../src/hooks";
import { memoryTransport } from "../src/transport";

afterEach(cleanup);

type Remaps = "sustain" | "soft";

/** The sustain pedal on its own controller. */
const SUSTAIN: RemapState = { remap: "sustain", learn: "off", controller: "CC 64", reversed: false };

/** The hook on a memory transport, whose page has had no snapshot. */
function setup() {
  const t = memoryTransport();
  const client = createClient(t.page);
  const { useRemap } = createHooks<Empty, Empty, Empty, Empty, Remaps>(client, {});
  /** Sends a snapshot of `remaps`, as the plugin does in reply to `ready`. */
  const snapshot = (...remaps: RemapState[]) =>
    act(() => t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [], values: [], remaps }));
  const shows = (state: RemapState) => act(() => t.native.send({ type: "remap", state }));
  /** What the page sent after its `ready`. */
  const sent = () => t.native.received.slice(1);
  return { t, client, useRemap, snapshot, shows, sent };
}

describe("useRemap", () => {
  test("shows no controller before the snapshot, and the remap's own after it", () => {
    const { useRemap, snapshot } = setup();
    const { result } = renderHook(() => useRemap("sustain"));
    expect(result.current).toMatchObject({ id: "sustain", learn: "off", controller: undefined, reversed: false });
    snapshot(SUSTAIN);
    expect(result.current).toMatchObject({ learn: "off", controller: "CC 64", reversed: false });
  });

  test("a control that mounts later shows the remap at once", () => {
    const { useRemap, snapshot } = setup();
    snapshot({ ...SUSTAIN, learn: "learned", controller: "CC 4", reversed: true });
    const renders: unknown[] = [];
    renderHook(() => renders.push(useRemap("sustain").controller));
    // The first render comes before the effect, which runs before the paint.
    expect(renders.at(-1)).toBe("CC 4");
  });

  test("follows each state that the plugin reports, and no other remap's", () => {
    const { useRemap, snapshot, shows } = setup();
    const { result } = renderHook(() => useRemap("sustain"));
    snapshot(SUSTAIN, { ...SUSTAIN, remap: "soft", controller: "CC 67" });
    const seen: unknown[] = [];
    const show = (state: RemapState) => {
      shows(state);
      const { learn, controller, reversed } = result.current;
      seen.push([learn, controller, reversed]);
    };
    show({ ...SUSTAIN, learn: "armed" });
    show({ ...SUSTAIN, learn: "learned", controller: "CC 4 on channel 2" });
    show({ ...SUSTAIN, learn: "learned", controller: "CC 4 on channel 2", reversed: true });
    show({ ...SUSTAIN, remap: "soft", learn: "learned", controller: "CC 5" });
    // Another target took its own controller.
    show({ remap: "sustain", learn: "off", reversed: false });
    expect(seen).toEqual([
      ["armed", "CC 64", false],
      ["learned", "CC 4 on channel 2", false],
      ["learned", "CC 4 on channel 2", true],
      ["learned", "CC 4 on channel 2", true],
      ["off", undefined, false],
    ]);
  });

  test("a state that repeats renders nothing", () => {
    const { useRemap, snapshot, shows } = setup();
    let renders = 0;
    renderHook(() => {
      renders += 1;
      return useRemap("sustain");
    });
    snapshot(SUSTAIN);
    const before = renders;
    shows({ ...SUSTAIN });
    expect(renders).toBe(before);
  });

  test("teaches, forgets, cancels and reverses the remap, in the order of the calls", () => {
    const { useRemap, snapshot, sent } = setup();
    const { result } = renderHook(() => useRemap("sustain"));
    // The first two wait for the snapshot.
    act(() => result.current.learnController());
    act(() => result.current.setReversed(true));
    expect(sent()).toEqual([]);
    snapshot(SUSTAIN);
    act(() => result.current.forgetController());
    act(() => result.current.cancelLearning());
    act(() => result.current.setReversed(false));
    expect(sent()).toEqual([
      { type: "learnRemap", remap: "sustain" },
      { type: "reverseRemap", remap: "sustain", reversed: true },
      { type: "forgetRemap", remap: "sustain" },
      { type: "cancelLearnRemap", remap: "sustain" },
      { type: "reverseRemap", remap: "sustain", reversed: false },
    ]);
  });

  test("a hook whose key changes shows and teaches the new remap", () => {
    const { useRemap, snapshot, shows, sent } = setup();
    snapshot(SUSTAIN, { ...SUSTAIN, remap: "soft", controller: "CC 67" });
    const { result, rerender } = renderHook(({ id }: { id: Remaps }) => useRemap(id), {
      initialProps: { id: "sustain" },
    });
    rerender({ id: "soft" });
    expect(result.current).toMatchObject({ id: "soft", controller: "CC 67" });
    act(() => result.current.learnController());
    expect(sent()).toEqual([{ type: "learnRemap", remap: "soft" }]);
    shows({ ...SUSTAIN, learn: "armed" });
    expect(result.current).toMatchObject({ learn: "off", controller: "CC 67" });
  });

  test("a hook whose new key has no state shows none", () => {
    const { useRemap, snapshot } = setup();
    snapshot(SUSTAIN);
    const { result, rerender } = renderHook(({ id }: { id: Remaps }) => useRemap(id), {
      initialProps: { id: "sustain" },
    });
    rerender({ id: "soft" });
    expect(result.current).toMatchObject({ id: "soft", controller: undefined });
  });

  test("a component that goes or changes its remap cancels the learn that it had armed", () => {
    const { useRemap, snapshot, sent } = setup();
    snapshot(SUSTAIN);
    const useCancelled = (id: Remaps) => {
      const remap = useRemap(id);
      useEffect(() => remap.cancelLearning, [remap.cancelLearning]);
    };
    const { rerender, unmount } = renderHook(({ id }: { id: Remaps }) => useCancelled(id), {
      initialProps: { id: "sustain" },
    });
    rerender({ id: "soft" });
    unmount();
    expect(sent()).toEqual([
      { type: "cancelLearnRemap", remap: "sustain" },
      { type: "cancelLearnRemap", remap: "soft" },
    ]);
  });

  test("a failed client shows its failure and sends nothing", () => {
    const { t, useRemap, snapshot, sent } = setup();
    const { result } = renderHook(() => useRemap("sustain"));
    snapshot(SUSTAIN);
    act(() => t.native.send({ type: "reject", protocol: 99, message: "too old" }));
    act(() => result.current.learnController());
    expect(result.current.failure?.message).toContain("protocol mismatch");
    expect(sent()).toEqual([]);
  });
});
