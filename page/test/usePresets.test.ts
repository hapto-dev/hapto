// `usePresets` shows the plugin's presets as it reports them, and loads,
// saves, renames and deletes them, each request settling with the plugin's
// reply. The fake WebView keeps presets as a plugin does.

import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";

import { createClient } from "../src/client";
import { PROTOCOL_VERSION, type PresetsState } from "../src/generated/protocol";
import { createHooks, webviewHooks } from "../src/hooks";
import { clearMocks, mockWebView } from "../src/mocks";
import { memoryTransport } from "../src/transport";

afterEach(() => {
  cleanup();
  clearMocks();
});

/** A synth's two factory presets and one of the user's, with the pad
    loaded and changed since. */
const PRESETS: PresetsState = {
  presets: [
    { kind: "factory", name: "Init" },
    { kind: "factory", name: "Warm pad", category: "Pad" },
    { kind: "user", name: "Mine" },
  ],
  current: { kind: "factory", name: "Warm pad" },
  modified: true,
};

/** The hook on a memory transport, whose page has had no snapshot. */
function setup() {
  const t = memoryTransport();
  const client = createClient(t.page);
  const { usePresets } = createHooks(client, {});
  /** Sends a snapshot with `presets`, as the plugin does in reply to
      `ready`. */
  const snapshot = (presets?: PresetsState) =>
    act(() =>
      t.native.send({
        type: "snapshot",
        protocol: PROTOCOL_VERSION,
        params: [],
        values: [],
        ...(presets ? { presets } : {}),
      }),
    );
  /** What the page sent after its `ready`. */
  const sent = () => t.native.received.slice(1);
  return { t, usePresets, snapshot, sent };
}

describe("usePresets", () => {
  test("shows none before the snapshot, and the plugin's after it", () => {
    const { usePresets, snapshot } = setup();
    const { result } = renderHook(() => usePresets());
    expect(result.current).toMatchObject({ presets: [], current: undefined, modified: false });
    snapshot(PRESETS);
    expect(result.current).toMatchObject(PRESETS);
  });

  test("a plugin without presets shows none", () => {
    const { usePresets, snapshot } = setup();
    const { result } = renderHook(() => usePresets());
    snapshot();
    expect(result.current.presets).toEqual([]);
  });

  test("follows each state that the plugin sends, from any origin", () => {
    const { t, usePresets, snapshot } = setup();
    const { result } = renderHook(() => usePresets());
    snapshot(PRESETS);
    // The host's preset menu loads the first.
    const loaded: PresetsState = { ...PRESETS, current: { kind: "factory", name: "Init" }, modified: false };
    act(() => t.native.send({ type: "presets", state: loaded }));
    expect(result.current).toMatchObject(loaded);
  });

  test("a request waits for the snapshot and settles with the plugin's reply", async () => {
    const { t, usePresets, snapshot, sent } = setup();
    const { result } = renderHook(() => usePresets());
    const load = result.current.load({ kind: "user", name: "Mine" });
    expect(sent()).toEqual([]);
    snapshot(PRESETS);
    expect(sent()).toEqual([{ type: "loadPreset", call: 1, preset: { kind: "user", name: "Mine" } }]);
    act(() => t.native.send({ type: "reply", call: 1, result: { status: "ok", value: null } }));
    await expect(load).resolves.toBeUndefined();

    const save = result.current.saveAs("a/b");
    act(() =>
      t.native.send({ type: "reply", call: 2, result: { status: "err", message: '"a/b" can\'t be a preset\'s name' } }),
    );
    await expect(save).rejects.toThrow("can't be a preset's name");
  });

  test("each request sends its message", () => {
    const { usePresets, snapshot, sent } = setup();
    const { result } = renderHook(() => usePresets());
    snapshot(PRESETS);
    const settle = (promise: Promise<void>) => promise.catch(() => {});
    void settle(result.current.saveAs("Lead"));
    void settle(result.current.rename("Lead", "Pluck"));
    void settle(result.current.remove("Pluck"));
    expect(sent()).toEqual([
      { type: "savePreset", call: 1, name: "Lead" },
      { type: "renamePreset", call: 2, name: "Lead", to: "Pluck" },
      { type: "deletePreset", call: 3, name: "Pluck" },
    ]);
  });
});

describe("usePresets on the fake WebView", () => {
  const { usePresets } = webviewHooks({});

  test("shows the fake's presets, and loads and saves as a plugin does", async () => {
    mockWebView({ presets: PRESETS });
    const { result } = renderHook(() => usePresets());
    expect(result.current.current).toEqual({ kind: "factory", name: "Warm pad" });

    await act(() => result.current.load({ kind: "factory", name: "Init" }));
    expect(result.current).toMatchObject({ current: { kind: "factory", name: "Init" }, modified: false });

    await act(() => result.current.saveAs("Lead"));
    expect(result.current.presets.map((preset) => preset.name)).toEqual(["Init", "Warm pad", "Mine", "Lead"]);
    expect(result.current.current).toEqual({ kind: "user", name: "Lead" });

    await act(() => result.current.rename("Lead", "Pluck"));
    expect(result.current.current).toEqual({ kind: "user", name: "Pluck" });
    await act(() => result.current.remove("Mine"));
    expect(result.current.presets.map((preset) => preset.name)).toEqual(["Init", "Warm pad", "Pluck"]);

    await expect(result.current.load({ kind: "user", name: "Gone" })).rejects.toThrow('no preset is named "Gone"');
  });

  test("a fake without presets refuses each request", async () => {
    mockWebView();
    const { result } = renderHook(() => usePresets());
    await expect(result.current.saveAs("Lead")).rejects.toThrow("the plugin has no presets");
  });

  test("the plugin's own state reaches the page through the fake's end", () => {
    const plugin = mockWebView({ presets: PRESETS });
    const { result } = renderHook(() => usePresets());
    act(() => plugin.presets({ ...PRESETS, modified: false }));
    expect(result.current.modified).toBe(false);
  });
});
