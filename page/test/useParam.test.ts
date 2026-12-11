import { act, renderHook } from "@testing-library/react";
import { useEffect } from "react";
import { describe, expect, test } from "vitest";

import { createClient, type Client } from "../src/client";
import { PROTOCOL_VERSION, type MenuItem, type PageMessage } from "../src/generated/protocol";
import { createHooks, type ChoiceParam } from "../src/hooks";
import type { ParamMenuItem } from "../src/menu";
import { memoryTransport, type MemoryTransport } from "../src/transport";
import { PARAMS } from "./generated/params";

function setup(wrap: (client: Client) => Client = (client) => client) {
  const t = memoryTransport();
  const client = wrap(createClient(t.page));
  // The native side is listening already, so writes and calls are sent at once.
  t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [], values: [] });
  const { useParam } = createHooks(client, PARAMS);
  const writes = () =>
    t.native.received.slice(1).map((m) => {
      if (m.type === "set") return `set:${m.normalized}`;
      if (m.type === "step") return `step:${m.steps}`;
      if (m.type === "enter") return `enter:${m.text}`;
      return m.type;
    });
  return { t, useParam, writes };
}

const state = (normalized: number, text = `t${normalized}`, param = "gain") => ({
  param,
  normalized,
  text,
  learn: "off" as const,
});

// A native side that answers as the protocol requires: every set with the
// snapped value (tenths here), every gesture end with whatever `store()`
// holds then.
function answer(t: MemoryTransport, store: () => number) {
  t.native.listen((m) => {
    if (m.type === "set") t.native.send({ type: "param", state: state(Math.round(m.normalized * 10) / 10) });
    if (m.type === "gestureEnd") t.native.send({ type: "param", state: state(store()) });
  });
}

describe("useParam", () => {
  test("seeds from the client cache on mount", () => {
    const { t, useParam } = setup();
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.4)], values: [] });
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.value).toBe(0.4);
    expect(result.current.text).toBe("t0.4");
  });

  test("seeds from the snapshot when it arrives after mount", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.value).toBe(0);
    expect(result.current.text).toBe("");
    act(() => t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.4)], values: [] }));
    expect(result.current.value).toBe(0.4);
  });

  test("applies a native change while idle", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => t.native.send({ type: "param", state: state(0.42) }));
    expect(result.current.value).toBe(0.42);
    expect(result.current.text).toBe("t0.42");
  });

  test("brackets one drag into begin, set..., end in order", () => {
    const { useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(0.25);
      result.current.onDrag(0.4);
      result.current.onDragEnd();
    });
    expect(writes()).toEqual(["gestureBegin", "set:0.25", "set:0.4", "gestureEnd"]);
  });

  test("a change during a drag never overwrites it; the drag end adopts the latest one", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(0.3);
    });
    act(() => t.native.send({ type: "param", state: state(0.8) }));
    act(() => t.native.send({ type: "param", state: state(0.9) }));
    expect(result.current.value).toBe(0.3);
    expect(result.current.text).toBe("t0.9");
    act(() => result.current.onDragEnd());
    expect(result.current.value).toBe(0.9);
    expect(result.current.text).toBe("t0.9");
  });

  test("a step, a reset or an entry inside a drag shows the native side's answer, and the next onDrag holds again", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => result.current.onDragStart());
    const writes = [
      { write: () => result.current.step(1), answer: 0.4 },
      { write: () => result.current.reset(), answer: 0.5 },
      { write: () => result.current.enter("-6 dB"), answer: 0.6 },
    ];
    for (const { write, answer } of writes) {
      act(() => result.current.onDrag(0.3));
      act(() => t.native.send({ type: "param", state: state(0.8) }));
      expect(result.current.value, `held before ${answer}`).toBe(0.3);
      // Only the native side has the value after the write.
      act(write);
      act(() => t.native.send({ type: "param", state: state(answer) }));
      expect(result.current.value).toBe(answer);
    }
    act(() => result.current.onDragEnd());
    expect(result.current.value).toBe(0.6);
  });

  test("a step that is not a whole number inside a drag leaves the dragged value shown", () => {
    const { t, useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(0.3);
      result.current.step(0.5);
    });
    act(() => t.native.send({ type: "param", state: state(0.8) }));
    expect(result.current.value).toBe(0.3);
    expect(writes()).toEqual(["gestureBegin", "set:0.3"]);
  });

  test("the answer to a drag's end wins over what arrived during the drag", () => {
    const { t, useParam } = setup();
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.5)], values: [] });
    // A host value that landed mid-drag stands at the close, so the end's
    // answer is 0.5 while the drag's own answers were 0.3.
    answer(t, () => 0.5);
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(0.33);
    });
    expect(result.current.value).toBe(0.33);
    act(() => result.current.onDragEnd());
    expect(result.current.value).toBe(0.5);
    expect(result.current.text).toBe("t0.5");
  });

  test("a drag end with its answers still in flight keeps the dragged value until they land", () => {
    const { t, useParam } = setup();
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.5)], values: [] });
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(0.33);
      result.current.onDragEnd();
    });
    expect(result.current.value).toBe(0.33); // not the pre-drag 0.5
    act(() => t.native.send({ type: "param", state: state(0.3) }));
    expect(result.current.value).toBe(0.3);
  });

  test("a one-shot set shows the native side's answer, even when the store did not move", () => {
    const { t, useParam } = setup();
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.5)], values: [] });
    const { result } = renderHook(() => useParam("gain"));
    act(() => result.current.setValue(0.3));
    expect(result.current.value).toBe(0.3);
    act(() => t.native.send({ type: "param", state: state(0.5) })); // refused, or snapped back
    expect(result.current.value).toBe(0.5);
  });

  test("a non-finite position is neither shown nor sent", () => {
    const { t, useParam, writes } = setup();
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.5)], values: [] });
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.setValue(Number.NaN);
      result.current.onDragStart();
      result.current.onDrag(Number.POSITIVE_INFINITY);
      result.current.onDragEnd();
    });
    expect(result.current.value).toBe(0.5);
    expect(writes()).toEqual(["gestureBegin", "gestureEnd"]);
  });

  test("a drag past either end shows and sends the end", () => {
    const { useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(1.4);
    });
    expect(result.current.value).toBe(1);
    act(() => {
      result.current.onDragEnd();
      result.current.setValue(-0.2);
    });
    expect(result.current.value).toBe(0);
    expect(writes()).toEqual(["gestureBegin", "set:1", "gestureEnd", "set:0"]);
  });

  test("re-sent identical states do not keep rendering", () => {
    const { t, useParam } = setup();
    let renders = 0;
    renderHook(() => {
      renders += 1;
      return useParam("gain");
    });
    act(() => t.native.send({ type: "param", state: state(0.4) }));
    const afterFirst = renders;
    for (let i = 0; i < 5; i += 1) act(() => t.native.send({ type: "param", state: state(0.4) }));
    // React may run the component once more before it bails out of an
    // unchanged state; a new state object per repeat would render five times.
    expect(renders - afterFirst).toBeLessThanOrEqual(1);
  });

  test("a second onDragStart or a stray onDragEnd sends nothing", () => {
    const { useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragEnd();
      result.current.onDragStart();
      result.current.onDragStart();
      result.current.onDragEnd();
    });
    expect(writes()).toEqual(["gestureBegin", "gestureEnd"]);
  });

  test("setValue outside a drag sends only a set", () => {
    const { useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => result.current.setValue(0.75));
    expect(result.current.value).toBe(0.75);
    expect(writes()).toEqual(["set:0.75"]);
  });

  test("unmount mid-drag sends gestureEnd and unbinds", () => {
    let binds = 0;
    let disposes = 0;
    const { t, useParam, writes } = setup((client) => ({
      ...client,
      bindParam(id, onState) {
        binds += 1;
        const bound = client.bindParam(id, onState);
        return {
          ...bound,
          dispose: () => {
            disposes += 1;
            bound.dispose();
          },
        };
      },
    }));
    const { result, unmount } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.onDragStart();
      result.current.onDrag(0.6);
    });
    expect(disposes).toBe(0);
    unmount();
    expect(writes()).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
    expect(binds).toBe(1);
    expect(disposes).toBe(1);
    // No listener left to throw on a later message.
    t.native.send({ type: "param", state: state(0.1) });
  });

  test("an id change mid-drag ends the old gesture, then binds the new id", () => {
    const { t, useParam, writes } = setup();
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [state(0.1), state(0.9, "p", "pan")], values: [] });
    const { result, rerender } = renderHook(({ id }: { id: "gain" | "pan" }) => useParam(id), {
      initialProps: { id: "gain" },
    });
    act(() => result.current.onDragStart());
    rerender({ id: "pan" });
    expect(t.native.received.at(-1)).toEqual({ type: "gestureEnd", param: "gain" });
    expect(result.current.value).toBe(0.9);
    expect(writes()).toEqual(["gestureBegin", "gestureEnd"]);
  });

  test("two controls on one parameter each send their own begin and end", () => {
    const { useParam, writes } = setup();
    const a = renderHook(() => useParam("gain"));
    const b = renderHook(() => useParam("gain"));
    act(() => {
      a.result.current.onDragStart();
      b.result.current.onDragStart();
      a.result.current.onDragEnd();
      b.result.current.onDragEnd();
    });
    expect(writes()).toEqual(["gestureBegin", "gestureBegin", "gestureEnd", "gestureEnd"]);
  });

  test("a protocol mismatch shows up as failure and writes are dropped", () => {
    const { t, useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.failure).toBeUndefined();
    act(() => t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION + 1, params: [], values: [] }));
    expect(result.current.failure?.message).toMatch(/protocol mismatch/);
    act(() => result.current.setValue(0.5));
    expect(writes()).toEqual([]);
  });
});

describe("useParam by kind", () => {
  test("gives the parameter's id, and its name and kind from the map", () => {
    const { useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.id).toBe("gain");
    expect(result.current.name).toBe("Gain");
    expect(result.current.kind).toBe("continuous");
  });

  test("sends a step, a reset and an entry, and shows the native side's answer", () => {
    const { t, useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => {
      result.current.step(-2);
      result.current.reset();
      result.current.enter("-6 dB");
    });
    expect(writes()).toEqual(["step:-2", "reset", "enter:-6 dB"]);
    act(() => t.native.send({ type: "param", state: state(0.75, "-6 dB") }));
    expect(result.current.value).toBe(0.75);
    expect(result.current.text).toBe("-6 dB");
  });

  test("a bool is on from one half, and turns on and off as a set does", () => {
    const { t, useParam, writes } = setup();
    const { result } = renderHook(() => useParam("bypass"));
    expect(result.current.on).toBe(false);
    act(() => result.current.setOn(true));
    expect(result.current.on).toBe(true);
    act(() => t.native.send({ type: "param", state: state(0, "Off", "bypass") }));
    expect(result.current.on).toBe(false);
    act(() => result.current.setValue(0.5));
    expect(result.current.on).toBe(true);
    act(() => result.current.setValue(0.49));
    expect(result.current.on).toBe(false);
    act(() => result.current.setOn(false));
    expect(writes()).toEqual(["set:1", "set:0.5", "set:0.49", "set:0"]);
  });

  test("a choice shows the label it snaps to and is chosen by label", () => {
    const t = memoryTransport();
    const client = createClient(t.page);
    t.native.send({ type: "snapshot", protocol: PROTOCOL_VERSION, params: [], values: [] });
    const MODES = { mode: { name: "Mode", kind: "choice", labels: ["a", "b", "c"] } } as const;
    const { useParam } = createHooks(client, MODES);
    const { result } = renderHook(() => useParam("mode"));
    expect(result.current.choices).toEqual(["a", "b", "c"]);
    expect(result.current.choice).toBe("a");
    act(() => result.current.setChoice("b"));
    act(() => result.current.setChoice("c"));
    expect(t.native.received.slice(1)).toEqual([
      { type: "set", param: "mode", normalized: 0.5 },
      { type: "set", param: "mode", normalized: 1 },
    ]);
    expect(result.current.choice).toBe("c");
    // Between labels it rounds as Rust snaps a choice, a tie to the even
    // index.
    act(() => result.current.setValue(0.3));
    expect(result.current.choice).toBe("b");
    act(() => result.current.setValue(0.25));
    expect(result.current.choice).toBe("a");
    act(() => result.current.setValue(0.75));
    expect(result.current.choice).toBe("c");
    // A label the choice doesn't have, which only a caller that took it as a
    // choice of any labels can pass, is ignored.
    const any: ChoiceParam = result.current;
    act(() => any.setChoice("d"));
    expect(t.native.received).toHaveLength(6);
  });

  test("an id the map lacks reads as a continuous parameter named by its id", () => {
    const { useParam } = setup();
    // A map older than the plugin, which the page's types can't see.
    const missing = useParam as (id: string) => ReturnType<typeof useParam>;
    const { result } = renderHook(() => missing("drive"));
    expect(result.current.id).toBe("drive");
    expect(result.current.name).toBe("drive");
    expect(result.current.kind).toBe("continuous");
  });

  test("its calls keep their identity from render to render", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("mode"));
    const first = result.current;
    act(() => t.native.send({ type: "param", state: state(1, "Warm", "mode") }));
    expect(result.current).not.toBe(first);
    for (const call of ["step", "reset", "enter", "setValue", "setChoice"] as const) {
      expect(result.current[call], call).toBe(first[call]);
    }
  });
});

/** Returns the `id` of the item `text` in the menu that `sent` opened. */
function idOf(sent: PageMessage | undefined, text: string): string {
  const find = (items: readonly MenuItem[]): string | undefined => {
    for (const item of items) {
      if (item.kind === "item" && item.text === text) return item.id;
      const inside = item.kind === "submenu" ? find(item.items) : undefined;
      if (inside !== undefined) return inside;
    }
    return undefined;
  };
  const id = sent?.type === "menu" ? find(sent.items) : undefined;
  if (id === undefined) throw new Error(`no item ${text} in ${JSON.stringify(sent)}`);
  return id;
}

describe("useParam's learn and menu", () => {
  test("shows the parameter's learn, and arms and forgets it", () => {
    const { t, useParam, writes } = setup();
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.learn).toBe("off");
    act(() => result.current.learnController());
    act(() => t.native.send({ type: "param", state: { ...state(0.5), learn: "armed" } }));
    expect(result.current.learn).toBe("armed");
    act(() => t.native.send({ type: "param", state: { ...state(0.5), learn: "learned" } }));
    expect(result.current.learn).toBe("learned");
    act(() => result.current.forgetController());
    act(() => result.current.cancelLearning());
    expect(writes()).toEqual(["learn", "forget", "cancelLearn"]);
  });

  test("a component that goes or changes its parameter cancels the learn that it had armed", () => {
    const { t, useParam } = setup();
    const useCancelled = (id: "gain" | "pan") => {
      const param = useParam(id);
      useEffect(() => param.cancelLearning, [param.cancelLearning]);
    };
    const { rerender, unmount } = renderHook(({ id }: { id: "gain" | "pan" }) => useCancelled(id), {
      initialProps: { id: "gain" },
    });
    expect(t.native.received.slice(1)).toEqual([]);
    rerender({ id: "pan" });
    expect(t.native.received.slice(1)).toEqual([{ type: "cancelLearn", param: "gain" }]);
    unmount();
    expect(t.native.received.slice(2)).toEqual([{ type: "cancelLearn", param: "pan" }]);
  });

  test("a learn that changes during a drag shows at once, and the drag keeps its value", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => result.current.onDragStart());
    act(() => result.current.onDrag(0.8));
    act(() => t.native.send({ type: "param", state: { ...state(0.3), learn: "learned" } }));
    expect(result.current.learn).toBe("learned");
    expect(result.current.value).toBe(0.8);
    act(() => result.current.onDragEnd());
    expect(result.current.value).toBe(0.3);
    expect(result.current.learn).toBe("learned");
  });

  test("names the controller that drives the parameter, and none before one does or once it is forgotten", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    const controllers = [result.current.controller];
    const shows = (controller?: string) => {
      // The learn state stays learned as one controller replaces another.
      const learned = controller === undefined ? {} : { learn: "learned" as const, controller };
      act(() => t.native.send({ type: "param", state: { ...state(0.5), ...learned } }));
      controllers.push(result.current.controller);
    };
    shows("CC 20");
    shows("CC 21 on channel 2");
    shows();
    expect(controllers).toEqual([undefined, "CC 20", "CC 21 on channel 2", undefined]);
  });

  test("a control that mounts later names the controller at once", () => {
    const { t, useParam } = setup();
    t.native.send({ type: "param", state: { ...state(0.5), learn: "learned", controller: "CC 20" } });
    const { result } = renderHook(() => useParam("gain"));
    expect(result.current.controller).toBe("CC 20");
  });

  test("a controller that changes during a drag shows at once, and the drag keeps its value", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    act(() => t.native.send({ type: "param", state: { ...state(0.5), learn: "learned", controller: "CC 20" } }));
    act(() => result.current.onDragStart());
    act(() => result.current.onDrag(0.8));
    act(() => t.native.send({ type: "param", state: { ...state(0.5), learn: "learned", controller: "CC 21" } }));
    expect(result.current.controller).toBe("CC 21");
    expect(result.current.value).toBe(0.8);
    act(() => result.current.onDragEnd());
    expect(result.current.controller).toBe("CC 21");
  });

  test("a menu sends the page's items, and the chosen one's action runs", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    const ran: string[] = [];
    act(() =>
      result.current.openMenu(12.5, 40, [
        { text: "Copy", action: () => ran.push("copy") },
        { separator: true },
        { text: "Range", items: [{ text: "Wide", action: () => ran.push("wide"), checked: true }] },
      ]),
    );
    const sent = t.native.received.at(-1);
    expect(sent).toEqual({
      type: "menu",
      param: "gain",
      x: 12.5,
      y: 40,
      items: [
        { kind: "item", id: expect.any(String), text: "Copy", enabled: true, checked: false },
        { kind: "separator" },
        {
          kind: "submenu",
          text: "Range",
          items: [{ kind: "item", id: expect.any(String), text: "Wide", enabled: true, checked: true }],
        },
      ],
    });
    act(() => t.native.send({ type: "menuChosen", param: "gain", item: idOf(sent, "Wide") }));
    expect(ran).toEqual(["wide"]);
  });

  test("a choice from an older menu of the parameter runs none of a newer menu's items", () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    const ran: string[] = [];
    act(() => result.current.openMenu(0, 0, [{ text: "Copy", action: () => ran.push("copy") }]));
    const older = idOf(t.native.received.at(-1), "Copy");
    act(() => result.current.openMenu(0, 0, [{ text: "Delete", action: () => ran.push("delete") }]));
    act(() => t.native.send({ type: "menuChosen", param: "gain", item: older }));
    expect(ran).toEqual([]);
  });

  test("a menu's items come from the native side, and each one's action chooses it", async () => {
    const { t, useParam } = setup();
    const { result } = renderHook(() => useParam("gain"));
    const listed = result.current.listMenu();
    expect(t.native.received.at(-1)).toEqual({ type: "listMenu", param: "gain" });
    t.native.send({
      type: "menuItems",
      param: "gain",
      items: [
        {
          kind: "submenu",
          text: "Automation",
          items: [{ kind: "item", id: "host:1", text: "Edit", enabled: true, checked: false }],
        },
        { kind: "separator" },
        { kind: "item", id: "hapto:learn", text: "Learn MIDI controller", enabled: true, checked: true },
      ],
    });
    const items = await listed;
    expect(items).toEqual([
      { text: "Automation", items: [{ text: "Edit", action: expect.any(Function), enabled: true, checked: false }] },
      { separator: true },
      { text: "Learn MIDI controller", action: expect.any(Function), enabled: true, checked: true },
    ]);
    const run = (item: ParamMenuItem | undefined) => {
      if (!item || !("action" in item) || !item.action) throw new Error("an item");
      item.action();
    };
    run(items[2]);
    expect(t.native.received.at(-1)).toEqual({ type: "choose", param: "gain", item: "hapto:learn" });
    const automation = items[0];
    run(automation && "items" in automation ? automation.items?.[0] : undefined);
    expect(t.native.received.at(-1)).toEqual({ type: "choose", param: "gain", item: "host:1" });
  });
});
