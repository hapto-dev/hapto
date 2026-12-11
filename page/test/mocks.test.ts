import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, test, vi } from "vitest";

import { webviewHooks, type Empty } from "../src/hooks";
import { HAND_BACK } from "../src/keys";
import { clearMocks, mockWebView } from "../src/mocks";
import { PROTOCOL_VERSION } from "../src/generated/protocol";
import type { WindowGlobals } from "../src/window";
import { PARAMS } from "./generated/params";
import { click } from "./keyScope";

interface Commands {
  version: { args: void; returns: string };
  rename: { args: { name: string }; returns: null };
}
interface Values {
  label: string;
}

// The hooks as a page's bindings make them, on the test's jsdom window.
const { useParam, useValue, useCommand } = webviewHooks<typeof PARAMS, Empty, Commands, Values>(PARAMS);
const scope = globalThis as WindowGlobals;

afterEach(() => {
  cleanup();
  clearMocks();
  vi.useRealTimers();
});

const ready = { type: "ready", protocol: PROTOCOL_VERSION } as const;

describe("mockWebView", () => {
  test("replies to ready with a snapshot of its parameters and values", () => {
    mockWebView({ params: { gain: { normalized: 0.5, text: "-24 dB" } }, values: { label: "Lead" } });
    const { result } = renderHook(() => ({ gain: useParam("gain"), label: useValue("label") }));
    expect(result.current.gain.value).toBe(0.5);
    expect(result.current.gain.text).toBe("-24 dB");
    expect(result.current.label.value).toBe("Lead");
  });

  test("leaves a value given as undefined out of the snapshot", () => {
    mockWebView({ values: { label: undefined } });
    const { result } = renderHook(() => useValue("label"));
    expect(result.current.value).toBeUndefined();
    expect(result.current.failure).toBeUndefined();
  });

  test("records what the page sends, and delivers what the test sends", () => {
    const native = mockWebView({ params: { gain: { normalized: 0.5, text: "-24 dB" } } });
    const { result } = renderHook(() => ({ gain: useParam("gain"), label: useValue("label") }));
    act(() => result.current.label.set("Bass"));
    act(() => native.send({ type: "param", state: { param: "gain", normalized: 0.25, text: "-30 dB", learn: "off" } }));
    expect(native.received).toEqual([ready, { type: "setValue", key: "label", value: "Bass" }]);
    expect(result.current.gain.text).toBe("-30 dB");
  });

  test("sends a parameter's state and a value by the names that the test gives", () => {
    const plugin = mockWebView({ params: { gain: { normalized: 0.5, text: "-24 dB" } }, values: { label: "Lead" } });
    const { result } = renderHook(() => ({ gain: useParam("gain"), label: useValue("label") }));
    act(() => plugin.param("gain", { normalized: 0.25, text: "-30 dB" }));
    act(() => plugin.value("label", "Bass"));
    expect(result.current.gain.value).toBe(0.25);
    expect(result.current.gain.text).toBe("-30 dB");
    expect(result.current.label.value).toBe("Bass");
  });

  test("gives a remap the state that the test names", () => {
    const { useRemap } = webviewHooks<typeof PARAMS, Empty, Commands, Values, "sustain" | "soft">(PARAMS);
    const plugin = mockWebView({ remaps: { sustain: { controller: "CC 64" } } });
    const { result } = renderHook(() => ({ sustain: useRemap("sustain"), soft: useRemap("soft") }));
    expect(result.current.sustain).toMatchObject({ learn: "off", controller: "CC 64", reversed: false });
    expect(result.current.soft.controller).toBeUndefined();
    act(() => result.current.sustain.learnController());
    act(() => plugin.remap("sustain", { learn: "learned", controller: "CC 4", reversed: true }));
    act(() => plugin.remap("soft", {}));
    expect(result.current.sustain).toMatchObject({ learn: "learned", controller: "CC 4", reversed: true });
    expect(result.current.soft).toMatchObject({ learn: "off", reversed: false });
    expect(plugin.received).toEqual([ready, { type: "learnRemap", remap: "sustain" }]);
  });

  test("replies to a command with what invoke returns, and with null for undefined", async () => {
    const asked: [string, unknown][] = [];
    mockWebView({
      invoke(command, args) {
        asked.push([command, args]);
        return command === "version" ? Promise.resolve("1.2.0") : undefined;
      },
    });
    const { result } = renderHook(() => ({ version: useCommand("version"), rename: useCommand("rename") }));
    await act(async () => {
      await expect(result.current.version.run()).resolves.toBe("1.2.0");
      await expect(result.current.rename.run({ name: "Lead" })).resolves.toBeNull();
    });
    // A command that takes no arguments sends none.
    expect(asked).toEqual([
      ["version", undefined],
      ["rename", { name: "Lead" }],
    ]);
  });

  test("fails a command with what invoke throws or rejects with", async () => {
    const failures = [
      () => {
        throw new Error("no such file");
      },
      () => Promise.reject(new Error("the disk is full")),
      () => {
        throw "the device is gone";
      },
    ];
    mockWebView({ invoke: () => failures.shift()?.() });
    const { result } = renderHook(() => useCommand("version"));
    await act(async () => {
      await expect(result.current.run()).rejects.toThrow(/^no such file$/);
      await expect(result.current.run()).rejects.toThrow(/^the disk is full$/);
      await expect(result.current.run()).rejects.toThrow(/^the device is gone$/);
    });
  });

  test("fails a command whose result JSON can't carry, and goes on", async () => {
    const results: unknown[] = [() => {}, 1n, "1.2.0"];
    mockWebView({ invoke: () => results.shift() });
    const { result } = renderHook(() => useCommand("version"));
    await act(async () => {
      await expect(result.current.run()).rejects.toThrow(/^the result of version isn't JSON$/);
      await expect(result.current.run()).rejects.toThrow(/BigInt/);
      await expect(result.current.run()).resolves.toBe("1.2.0");
    });
  });

  test("fails every command when it has no invoke", async () => {
    mockWebView();
    const { result } = renderHook(() => useCommand("version"));
    await act(async () => {
      await expect(result.current.run()).rejects.toThrow(/^mockWebView has no invoke for version$/);
    });
  });

  test("gives a parameter's learn as the test says, and off otherwise", () => {
    mockWebView({ params: { gain: { normalized: 0.5, text: "-24 dB", learn: "learned" }, pan: { normalized: 0.5, text: "C" } } });
    const { result } = renderHook(() => ({ gain: useParam("gain"), pan: useParam("pan") }));
    expect(result.current.gain.learn).toBe("learned");
    expect(result.current.pan.learn).toBe("off");
  });

  test("gives a parameter the controller that the test names, which is learned unless the test says otherwise", () => {
    const plugin = mockWebView({ params: { gain: { normalized: 0.5, text: "-24 dB", controller: "CC 20" } } });
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.controller).toBe("CC 20");
    expect(result.current.learn).toBe("learned");
    act(() => plugin.param("gain", { normalized: 0.5, text: "-24 dB", controller: "CC 20", learn: "armed" }));
    expect(result.current.controller).toBe("CC 20");
    expect(result.current.learn).toBe("armed");
    act(() => plugin.param("gain", { normalized: 0.5, text: "-24 dB" }));
    expect(result.current.controller).toBeUndefined();
    expect(result.current.learn).toBe("off");
  });

  test("chooses in a menu the item of the page's whose text menu returns", () => {
    const asked: [string, string[]][] = [];
    mockWebView({
      menu(param, items) {
        asked.push([param, items.map((item) => item.kind)]);
        return "Wide";
      },
    });
    const { result } = renderHook(() => useParam("gain"));
    const ran: string[] = [];
    act(() =>
      result.current.openMenu(1, 2, [
        { text: "Copy", action: () => ran.push("copy") },
        { text: "Range", items: [{ text: "Wide", action: () => ran.push("wide") }] },
      ]),
    );
    expect(asked).toEqual([["gain", ["item", "submenu"]]]);
    expect(ran).toEqual(["wide"]);
  });

  test("chooses no disabled item, and fills in what a listed item leaves out", async () => {
    mockWebView({
      menu: () => "Copy",
      listMenu: () => [{ kind: "item", id: "host:0", text: "Edit" }],
    });
    const { result } = renderHook(() => useParam("gain"));
    const ran: string[] = [];
    act(() => result.current.openMenu(0, 0, [{ text: "Copy", action: () => ran.push("copy"), enabled: false }]));
    expect(ran).toEqual([]);
    const items = await act(() => result.current.listMenu());
    expect(result.current.failure).toBeUndefined();
    expect(items).toEqual([{ text: "Edit", action: expect.any(Function), enabled: true, checked: false }]);
  });

  test("chooses nothing in a menu when it has no menu, or menu returns no text of the page's", () => {
    const ran: string[] = [];
    const items = [{ text: "Copy", action: () => ran.push("copy") }];
    mockWebView();
    const first = renderHook(() => useParam("gain"));
    act(() => first.result.current.openMenu(0, 0, items));
    first.unmount();
    mockWebView({ menu: () => "Learn MIDI controller" });
    const second = renderHook(() => useParam("gain"));
    act(() => second.result.current.openMenu(0, 0, items));
    expect(ran).toEqual([]);
  });

  test("lists a menu's items with what listMenu returns, and none without it", async () => {
    mockWebView({
      listMenu: (param) => [{ kind: "item", id: `${param}:learn`, text: "Learn MIDI controller", enabled: true, checked: false }],
    });
    const { result } = renderHook(() => useParam("gain"));
    const items = await act(() => result.current.listMenu());
    expect(items.map((item) => ("text" in item ? item.text : "-"))).toEqual(["Learn MIDI controller"]);
    mockWebView();
    const bare = renderHook(() => useParam("gain"));
    expect(await act(() => bare.result.current.listMenu())).toEqual([]);
  });

  test("leaves the keyboard's hand-back out of what the page sends", () => {
    vi.useFakeTimers();
    const native = mockWebView();
    const post = vi.spyOn(scope.ipc as { postMessage(text: string): void }, "postMessage");
    renderHook(() => useParam("gain"));
    // A click on a button, which needs no keys, gives the keyboard back.
    const button = document.body.appendChild(document.createElement("button"));
    button.focus();
    click(button);
    button.remove();
    expect(post).toHaveBeenCalledWith(HAND_BACK);
    expect(native.received).toEqual([ready]);
  });

  test("starts each fake with a new client, and a replaced fake delivers nothing", () => {
    const first = mockWebView({ values: { label: "Lead" } });
    renderHook(() => useValue("label"));
    const firstClient = scope.__haptoClient;
    mockWebView({ values: { label: "Bass" } });
    const { result } = renderHook(() => useValue("label"));
    expect(scope.__haptoClient).not.toBe(firstClient);
    expect(result.current.value).toBe("Bass");
    act(() => first.send({ type: "value", state: { key: "label", value: "stale" } }));
    expect(result.current.value).toBe("Bass");
  });

  test("moves mounted hooks to the new client when they render again", async () => {
    mockWebView({
      params: { gain: { normalized: 0.5, text: "-24 dB" } },
      values: { label: "Lead" },
      invoke: () => "1.0.0",
    });
    const { result, rerender } = renderHook(() => ({
      gain: useParam("gain"),
      label: useValue("label"),
      version: useCommand("version"),
    }));
    const second = mockWebView({
      params: { gain: { normalized: 0.75, text: "-12 dB" } },
      values: { label: "Bass" },
      invoke: () => "2.0.0",
    });
    rerender();
    expect(result.current.gain.text).toBe("-12 dB");
    expect(result.current.label.value).toBe("Bass");
    act(() => second.send({ type: "param", state: { param: "gain", normalized: 1, text: "0 dB", learn: "off" } }));
    expect(result.current.gain.text).toBe("0 dB");
    await act(async () => {
      await expect(result.current.version.run()).resolves.toBe("2.0.0");
    });
  });
});

describe("clearMocks", () => {
  test("closes the window's client and removes the fake", () => {
    const native = mockWebView();
    renderHook(() => useParam("gain"));
    expect(scope.__haptoClient).toBeDefined();
    clearMocks();
    expect(scope.__haptoClient).toBeUndefined();
    expect(scope.__hapto).toBeUndefined();
    expect(scope.ipc).toBeUndefined();
    act(() => native.send({ type: "param", state: { param: "gain", normalized: 1, text: "0 dB", learn: "off" } }));
    expect(native.received).toEqual([ready]);
  });

  test("leaves a command in flight unsettled", async () => {
    mockWebView({ invoke: () => new Promise(() => {}) });
    const { result } = renderHook(() => useCommand("version"));
    let settled = false;
    act(() => {
      result.current.run().then(
        () => (settled = true),
        () => (settled = true),
      );
    });
    clearMocks();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(settled).toBe(false);
  });

  test("stops the old client, which sends nothing to the next fake", () => {
    vi.useFakeTimers();
    // With no fake, no snapshot arrives, so the client sends ready again every
    // second until it is stopped.
    renderHook(() => useParam("gain"));
    clearMocks();
    const native = mockWebView();
    vi.advanceTimersByTime(5000);
    expect(native.received).toEqual([]);
  });

  test("leaves the next hook to make a new client, which sends ready again", () => {
    mockWebView();
    renderHook(() => useParam("gain"));
    clearMocks();
    const native = mockWebView({ params: { gain: { normalized: 0.75, text: "-12 dB" } } });
    const { result } = renderHook(() => useParam("gain"));
    expect(native.received).toEqual([ready]);
    expect(result.current.text).toBe("-12 dB");
  });

  test("does nothing in a window with no fake and no client", () => {
    expect(() => clearMocks()).not.toThrow();
  });
});
