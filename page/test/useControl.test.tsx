import { act, fireEvent, render } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { createClient } from "../src/client";
import { useControl, type ControlOptions } from "../src/control";
import { PROTOCOL_VERSION, type NativeMessage, type PageMessage } from "../src/generated/protocol";
import { createHooks } from "../src/hooks";
import { memoryTransport } from "../src/transport";
import { PARAMS } from "./generated/params";

// jsdom has no pointer capture, so each test gets a stand-in that records
// its calls. An element has the pointer from its first press on, until it
// leaves the page.
const capture = vi.fn();
beforeEach(() => {
  capture.mockClear();
  HTMLElement.prototype.setPointerCapture = capture;
  HTMLElement.prototype.hasPointerCapture = function () {
    return this.isConnected && capture.mock.contexts.includes(this);
  };
});

/** Whether the user could start to select the page's text now. Selecting
    starts on whatever is under the pointer. */
const selects = () =>
  document.body.dispatchEvent(new Event("selectstart", { bubbles: true, cancelable: true }));
// The wheel's tests count its quiet time on fake timers.
afterEach(() => {
  vi.useRealTimers();
});

const SNAPSHOT: NativeMessage = {
  type: "snapshot",
  protocol: PROTOCOL_VERSION,
  params: [
    { param: "gain", normalized: 0.5, text: "-24 dB", learn: "off" },
    { param: "pan", normalized: 0.1, text: "L", learn: "off" },
    { param: "bypass", normalized: 0, text: "Off", learn: "off" },
    { param: "mode", normalized: 0, text: "Clean", learn: "off" },
  ],
  values: [],
};

/** A message the page sent, short: `set:0.5`, `step:1`, or its type. */
function short(message: PageMessage): string {
  if (message.type === "set") return `set:${message.normalized}`;
  if (message.type === "step") return `step:${message.steps}`;
  return message.type;
}

/** A client whose native side has sent `SNAPSHOT`, and its hooks. */
function connected() {
  const t = memoryTransport();
  const client = createClient(t.page);
  t.native.send(SNAPSHOT);
  const { useParam } = createHooks(client, PARAMS);
  const sent = () => t.native.received.slice(1).map(short);
  return { t, useParam, sent };
}

/** A control of its own on the parameter `id`: the gain at 0.5, the bypass
    off, the mode on "Clean". */
function setup(id: keyof typeof PARAMS, options?: ControlOptions) {
  const { t, useParam } = connected();
  function Control() {
    return <div data-testid="control" {...useControl(useParam(id), options)} />;
  }
  const view = render(<Control />);
  const element = view.getByTestId("control");
  const sent = () => t.native.received.slice(1).map(short);
  /** The positions the drag sent. */
  const sets = () => t.native.received.flatMap((m) => (m.type === "set" ? [m.normalized] : []));
  return { t, view, element, sent, sets };
}

/** The first pointer, its main button down. */
const pointer = { pointerId: 1, button: 0, buttons: 1 };

describe("a slider", () => {
  test("has its role, its value and its name, and joins the tab order", () => {
    const { element } = setup("gain");
    expect(element.getAttribute("role")).toBe("slider");
    expect(element.tabIndex).toBe(0);
    expect(element.getAttribute("aria-label")).toBe("Gain");
    expect(element.getAttribute("aria-valuenow")).toBe("0.5");
    expect(element.getAttribute("aria-valuetext")).toBe("-24 dB");
    expect(element.getAttribute("aria-orientation")).toBe("vertical");
  });

  test("a drag up moves it by its travel in one gesture, and Shift makes it ten times finer", () => {
    const { element, sent, sets } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 80 });
    // Shift goes down: the drag goes on from where it is.
    fireEvent.pointerMove(element, { ...pointer, clientY: 80, shiftKey: true });
    fireEvent.pointerMove(element, { ...pointer, clientY: 60, shiftKey: true });
    fireEvent.pointerUp(element, pointer);
    expect(sent()).toEqual(["gestureBegin", "set:0.6", expect.stringMatching(/^set:/), "gestureEnd"]);
    expect(sets()[1]).toBeCloseTo(0.61);
  });

  test("a drag along the horizontal axis moves it up to the right", () => {
    const { element, sets } = setup("gain", { drag: "horizontal", travel: 100 });
    expect(element.getAttribute("aria-orientation")).toBe("horizontal");
    fireEvent.pointerDown(element, { ...pointer, clientX: 50 });
    fireEvent.pointerMove(element, { ...pointer, clientX: 60 });
    fireEvent.pointerMove(element, { ...pointer, clientX: 30 });
    expect(sets()).toEqual([0.6, 0.3]);
  });

  test("a drag past an end stops there, and sends nothing more", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, clientY: 500 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 0 });
    fireEvent.pointerMove(element, { ...pointer, clientY: -100 });
    fireEvent.pointerCancel(element, pointer);
    expect(sent()).toEqual(["gestureBegin", "set:1", "gestureEnd"]);
  });

  test("captures the pointer, and a lost capture ends the drag", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    expect(capture).toHaveBeenCalledWith(1);
    fireEvent.pointerMove(element, { ...pointer, clientY: 80 });
    fireEvent.lostPointerCapture(element, pointer);
    fireEvent.pointerMove(element, { ...pointer, clientY: 60 });
    expect(sent()).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
  });

  test("a second pointer is ignored, and a press of the same pointer ends a drag whose release went elsewhere", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 80 });
    fireEvent.pointerDown(element, { pointerId: 2, button: 0, buttons: 1, clientY: 0 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 60 });
    expect(sent()).toEqual(["gestureBegin", "set:0.6", "set:0.7"]);
    // The release went elsewhere, so the next press ends that drag first.
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 120 });
    fireEvent.pointerUp(element, pointer);
    expect(sent().slice(3)).toEqual(["gestureEnd", "gestureBegin", expect.stringMatching(/^set:/), "gestureEnd"]);
  });

  test("a move with no button down ends a drag whose release went elsewhere", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 80 });
    fireEvent.pointerMove(element, { ...pointer, buttons: 0, clientY: 40 });
    fireEvent.pointerMove(element, { ...pointer, buttons: 0, clientY: 20 });
    expect(sent()).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
  });

  test("a click opens no gesture, and another pointer or button does nothing", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, button: 2, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 50 });
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(element, { pointerId: 2, clientY: 50 });
    fireEvent.pointerUp(element, pointer);
    expect(sent()).toEqual([]);
  });

  test("the arrow keys move it by its step, Page Up and Page Down by ten, and Home and End to its ends", () => {
    const { element, sent } = setup("gain");
    for (const key of ["ArrowUp", "ArrowRight", "ArrowDown", "ArrowLeft", "PageUp", "PageDown", "Home", "End"]) {
      expect(fireEvent.keyDown(element, { key }), key).toBe(false);
      fireEvent.keyUp(element, { key });
    }
    // A press of a key that steps is a gesture of one step.
    const steps = ["step:1", "step:1", "step:-1", "step:-1", "step:10", "step:-10"];
    expect(sent()).toEqual([...steps.flatMap((step) => ["gestureBegin", step, "gestureEnd"]), "set:0", "set:1"]);
  });

  test("a held key is one gesture, and the value follows the native side while it is held", () => {
    const { t, element, sent } = setup("gain");
    fireEvent.keyDown(element, { key: "ArrowUp" });
    fireEvent.keyDown(element, { key: "ArrowUp", repeat: true });
    act(() => t.native.send({ type: "param", state: { param: "gain", normalized: 0.52, text: "-23 dB", learn: "off" } }));
    expect(element.getAttribute("aria-valuenow")).toBe("0.52");
    fireEvent.keyDown(element, { key: "ArrowUp", repeat: true });
    fireEvent.keyUp(element, { key: "ArrowUp" });
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:1", "step:1", "gestureEnd"]);
  });

  test("two held keys are one gesture until both are released, and a blur releases them", () => {
    const { element, sent } = setup("gain");
    fireEvent.keyDown(element, { key: "ArrowUp" });
    fireEvent.keyDown(element, { key: "PageUp" });
    fireEvent.keyUp(element, { key: "ArrowUp" });
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:10"]);
    // The release of Page Up goes elsewhere, as when the window loses the
    // focus.
    fireEvent.blur(element);
    fireEvent.keyUp(element, { key: "PageUp" });
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:10", "gestureEnd"]);
  });

  test("a key it doesn't use, or one with a shortcut's modifier, is left alone", () => {
    const { element, sent } = setup("gain");
    expect(fireEvent.keyDown(element, { key: "a" })).toBe(true);
    expect(fireEvent.keyDown(element, { key: "ArrowUp", ctrlKey: true })).toBe(true);
    expect(fireEvent.keyDown(element, { key: "ArrowUp", metaKey: true })).toBe(true);
    expect(fireEvent.keyDown(element, { key: "ArrowUp", altKey: true })).toBe(true);
    expect(sent()).toEqual([]);
  });

  test("a key whose name changes before its release still ends its gesture", () => {
    const { element, sent } = setup("gain");
    // An arrow on the numeric pad with Shift, and Shift let go first.
    fireEvent.keyDown(element, { key: "ArrowUp", code: "Numpad8", shiftKey: true });
    fireEvent.keyUp(element, { key: "8", code: "Numpad8" });
    expect(sent()).toEqual(["gestureBegin", "step:1", "gestureEnd"]);
  });

  test("the wheel moves it by one step for each event, and the page doesn't scroll", () => {
    const { element, sent } = setup("mode");
    expect(fireEvent.wheel(element, { deltaY: -100 })).toBe(false);
    expect(fireEvent.wheel(element, { deltaY: 3 })).toBe(false);
    expect(fireEvent.wheel(element, { deltaX: 40 })).toBe(true);
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:-1"]);
  });

  test("a run of wheel events is one gesture, which ends once the wheel has been quiet", () => {
    vi.useFakeTimers();
    const { element, sent } = setup("gain");
    fireEvent.wheel(element, { deltaY: -100 });
    vi.advanceTimersByTime(250);
    fireEvent.wheel(element, { deltaY: -100 });
    vi.advanceTimersByTime(299);
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:1"]);
    vi.advanceTimersByTime(1);
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:1", "gestureEnd"]);
    // A later event starts another gesture.
    fireEvent.wheel(element, { deltaY: 100 });
    expect(sent().slice(4)).toEqual(["gestureBegin", "step:-1"]);
  });

  test("the wheel and a held key share one gesture, which ends when both are done", () => {
    vi.useFakeTimers();
    const { element, sent } = setup("gain");
    fireEvent.keyDown(element, { key: "ArrowUp" });
    fireEvent.wheel(element, { deltaY: -100 });
    fireEvent.keyUp(element, { key: "ArrowUp" });
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:1"]);
    vi.advanceTimersByTime(300);
    expect(sent()).toEqual(["gestureBegin", "step:1", "step:1", "gestureEnd"]);
  });

  test("a pointer's press ends a gesture of steps, and its drag is a gesture of its own", () => {
    const { element, sent } = setup("gain");
    fireEvent.keyDown(element, { key: "ArrowUp" });
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    expect(sent()).toEqual(["gestureBegin", "step:1", "gestureEnd"]);
    fireEvent.keyDown(element, { key: "ArrowUp", repeat: true });
    fireEvent.pointerMove(element, { ...pointer, clientY: 80 });
    fireEvent.pointerUp(element, pointer);
    fireEvent.keyUp(element, { key: "ArrowUp" });
    expect(sent().slice(3)).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
  });

  test("a press of another button, or a blur, ends a gesture of steps at once", () => {
    vi.useFakeTimers();
    const { element, sent } = setup("gain");
    fireEvent.keyDown(element, { key: "ArrowUp" });
    fireEvent.pointerDown(element, { ...pointer, button: 2, clientY: 100 });
    expect(sent()).toEqual(["gestureBegin", "step:1", "gestureEnd"]);
    fireEvent.wheel(element, { deltaY: -100 });
    fireEvent.blur(element);
    expect(sent().slice(3)).toEqual(["gestureBegin", "step:1", "gestureEnd"]);
    vi.advanceTimersByTime(1000);
    expect(sent()).toHaveLength(6);
  });

  test("an unmount ends a gesture of steps, and the wheel's quiet time ends nothing after it", () => {
    vi.useFakeTimers();
    const { view, element, sent } = setup("gain");
    fireEvent.wheel(element, { deltaY: -100 });
    view.unmount();
    expect(sent()).toEqual(["gestureBegin", "step:1", "gestureEnd"]);
    vi.advanceTimersByTime(1000);
    expect(sent()).toHaveLength(3);
  });

  test("a new parameter under a held key ends the gesture on the old one", () => {
    const { t, useParam } = connected();
    let select = (_: "gain" | "pan") => {};
    function Band() {
      const [id, setId] = useState<"gain" | "pan">("gain");
      select = setId;
      return <div data-testid="band" {...useControl(useParam(id))} />;
    }
    const band = render(<Band />).getByTestId("band");
    fireEvent.keyDown(band, { key: "ArrowUp" });
    act(() => select("pan"));
    fireEvent.keyDown(band, { key: "ArrowUp", repeat: true });
    fireEvent.keyUp(band, { key: "ArrowUp" });
    const sent = t.native.received.slice(1).map((m) => `${short(m)} ${"param" in m ? m.param : ""}`);
    expect(sent).toEqual([
      "gestureBegin gain",
      "step:1 gain",
      "gestureEnd gain",
      "gestureBegin pan",
      "step:1 pan",
      "gestureEnd pan",
    ]);
  });

  test("the keys and the wheel do nothing during a drag", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.wheel(element, { deltaY: -100 });
    fireEvent.keyDown(element, { key: "ArrowUp" });
    fireEvent.pointerUp(element, pointer);
    expect(sent()).toEqual([]);
  });

  test("an unmount mid-drag ends the drag, and the parameter shows the native side again", () => {
    const { t, useParam, sent } = connected();
    let hide = () => {};
    let shown = 0;
    function Knob({ gain }: { gain: ReturnType<typeof useParam<"gain">> }) {
      return <div data-testid="knob" {...useControl(gain)} />;
    }
    function Panel() {
      const gain = useParam("gain");
      const [visible, setVisible] = useState(true);
      hide = () => setVisible(false);
      shown = gain.value;
      return visible ? <Knob gain={gain} /> : null;
    }
    const view = render(<Panel />);
    const knob = view.getByTestId("knob");
    fireEvent.pointerDown(knob, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(knob, { ...pointer, clientY: 80 });
    act(() => hide());
    expect(sent()).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
    act(() => t.native.send({ type: "param", state: { param: "gain", normalized: 0.9, text: "x", learn: "off" } }));
    expect(shown).toBe(0.9);
  });

  test("a new parameter mid-drag ends the drag on the old one, and the rest of the drag sends nothing", () => {
    const { useParam, sent } = connected();
    let select = (_: "gain" | "pan") => {};
    function Band() {
      const [id, setId] = useState<"gain" | "pan">("gain");
      select = setId;
      return <div data-testid="band" {...useControl(useParam(id))} />;
    }
    const view = render(<Band />);
    const band = view.getByTestId("band");
    fireEvent.pointerDown(band, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(band, { ...pointer, clientY: 80 });
    act(() => select("pan"));
    fireEvent.pointerMove(band, { ...pointer, clientY: 60 });
    fireEvent.pointerUp(band, pointer);
    expect(sent()).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
  });

  test("a drag neither scrolls the page nor selects its text", () => {
    const { element } = setup("gain");
    expect(element.style.touchAction).toBe("none");
    expect(selects()).toBe(true);
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    expect(selects()).toBe(false);
    fireEvent.pointerMove(element, { ...pointer, clientY: 80 });
    expect(selects()).toBe(false);
    fireEvent.pointerUp(element, pointer);
    expect(selects()).toBe(true);
  });

  test("an element replaced during its drag leaves the page's text free to select", () => {
    const { useParam } = connected();
    let replace = () => {};
    function Knob() {
      const [key, setKey] = useState(0);
      replace = () => setKey(1);
      const control = useControl(useParam("gain"));
      return <div key={key} data-testid="knob" {...control} />;
    }
    const view = render(<Knob />);
    fireEvent.pointerDown(view.getByTestId("knob"), { ...pointer, clientY: 100 });
    expect(selects()).toBe(false);
    act(() => replace());
    expect(selects()).toBe(true);
  });

  test("a ref that changes at each render, and an unmount, leave no listener behind", () => {
    const { useParam } = connected();
    const added = vi.spyOn(document, "addEventListener");
    const removed = vi.spyOn(document, "removeEventListener");
    const count = (spy: typeof added | typeof removed) =>
      spy.mock.calls.filter(([type]) => type === "selectstart").length;
    try {
      function Knob() {
        return <div {...useControl(useParam("gain"), { ref: () => {} })} />;
      }
      const view = render(<Knob />);
      view.rerender(<Knob />);
      expect(count(added) - count(removed)).toBe(1);
      view.unmount();
      expect(count(added) - count(removed)).toBe(0);
    } finally {
      added.mockRestore();
      removed.mockRestore();
    }
  });

  test("gets a ref of the page's own beside its own", () => {
    const { t, useParam } = connected();
    const mine = { current: null as HTMLElement | null };
    let called: HTMLElement | null = null;
    function Knobs() {
      return (
        <>
          <div data-testid="object" {...useControl(useParam("gain"), { ref: mine })} />
          <div data-testid="callback" {...useControl(useParam("pan"), { ref: (e) => void (called = e) })} />
        </>
      );
    }
    const view = render(<Knobs />);
    const object = view.getByTestId("object");
    expect(mine.current).toBe(object);
    expect(called).toBe(view.getByTestId("callback"));
    // The wheel still works.
    fireEvent.wheel(object, { deltaY: -100 });
    expect(t.native.received.at(-1)).toEqual({ type: "step", param: "gain", steps: 1 });
    view.unmount();
    expect(mine.current).toBeNull();
    expect(called).toBeNull();
  });

  // Once a browser starts a drag of its own, Chromium cancels the pointer and
  // WebKit sends the page nothing more.
  test("keeps its pointer from the browser's own drag of a picture or of selected text", () => {
    const { useParam, sent } = connected();
    function Knob() {
      return (
        <div data-testid="knob" {...useControl(useParam("gain"))}>
          <img alt="" />
        </div>
      );
    }
    const view = render(<Knob />);
    const picture = view.container.querySelector("img")!;
    fireEvent.pointerDown(picture, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(picture, { ...pointer, clientY: 80 });
    expect(fireEvent.dragStart(picture)).toBe(false);
    fireEvent.pointerUp(picture, pointer);
    expect(sent()).toEqual(["gestureBegin", "set:0.6", "gestureEnd"]);
    expect(view.getByTestId("knob").style.getPropertyValue("-webkit-user-select")).toBe("none");
  });

  test("a double-click resets it", () => {
    const { element, sent } = setup("gain");
    fireEvent.doubleClick(element);
    expect(sent()).toEqual(["reset"]);
  });
});

describe("a switch", () => {
  test("has its role, its state and its name", () => {
    const { element } = setup("bypass");
    expect(element.getAttribute("role")).toBe("switch");
    expect(element.getAttribute("aria-checked")).toBe("false");
    expect(element.getAttribute("aria-label")).toBe("Bypass");
    expect(element.tabIndex).toBe(0);
  });

  test("a click, Enter or Space turns it over", () => {
    const { element, sent } = setup("bypass");
    fireEvent.click(element);
    expect(element.getAttribute("aria-checked")).toBe("true");
    expect(fireEvent.keyDown(element, { key: "Enter" })).toBe(false);
    expect(fireEvent.keyDown(element, { key: " " })).toBe(false);
    expect(fireEvent.keyDown(element, { key: "ArrowUp" })).toBe(true);
    expect(fireEvent.keyDown(element, { key: "Enter", ctrlKey: true })).toBe(true);
    expect(sent()).toEqual(["set:1", "set:0", "set:1"]);
    expect(element.style.touchAction).toBe("");
  });

  test("on a button, Enter and Space are left to the button's own click", () => {
    const { useParam, sent } = connected();
    function Switch() {
      return <button type="button" {...useControl(useParam("bypass"))} />;
    }
    const button = render(<Switch />).getByRole("switch");
    expect(fireEvent.keyDown(button, { key: "Enter" })).toBe(true);
    expect(fireEvent.keyDown(button, { key: " " })).toBe(true);
    fireEvent.click(button);
    expect(sent()).toEqual(["set:1"]);
  });

  test("takes no drag, wheel or double-click", () => {
    const { element, sent } = setup("bypass");
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, clientY: 0 });
    fireEvent.pointerUp(element, pointer);
    expect(fireEvent.wheel(element, { deltaY: -100 })).toBe(true);
    fireEvent.doubleClick(element);
    expect(sent()).toEqual([]);
  });
});

describe("the keyboard", () => {
  test("is the control's while it has the focus from the keyboard, until a pointer presses it", () => {
    const { element } = setup("gain");
    const visible = vi.spyOn(element, "matches").mockReturnValue(false);
    act(() => element.focus());
    expect(element.hasAttribute("data-hapto-keys")).toBe(false);
    act(() => element.blur());

    visible.mockReturnValue(true);
    act(() => element.focus());
    expect(visible).toHaveBeenCalledWith(":focus-visible");
    expect(element.hasAttribute("data-hapto-keys")).toBe(true);
    act(() => element.blur());
    expect(element.hasAttribute("data-hapto-keys")).toBe(false);

    // A press leaves the keys with the host, as a range input does, though
    // the focus stays.
    act(() => element.focus());
    expect(element.hasAttribute("data-hapto-keys")).toBe(true);
    fireEvent.pointerDown(element, { ...pointer, clientY: 100 });
    fireEvent.pointerUp(element, pointer);
    expect(element.hasAttribute("data-hapto-keys")).toBe(false);
  });
});

describe("a control's menu", () => {
  test("a right-click opens the parameter's menu at the pointer, with the page's items", () => {
    const ran: string[] = [];
    const { t, element } = setup("gain", { menu: [{ text: "Copy", action: () => ran.push("copy") }] });
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 30, clientY: 45 });
    act(() => {
      element.dispatchEvent(event);
    });
    expect(event.defaultPrevented).toBe(true);
    const sent = t.native.received.at(-1);
    expect(sent).toEqual({
      type: "menu",
      param: "gain",
      x: 30,
      y: 45,
      items: [{ kind: "item", id: expect.any(String), text: "Copy", enabled: true, checked: false }],
    });
    const copy = sent?.type === "menu" && sent.items[0]?.kind === "item" ? sent.items[0].id : "";
    act(() => t.native.send({ type: "menuChosen", param: "gain", item: copy }));
    expect(ran).toEqual(["copy"]);
  });

  test("a control inside another opens its own menu alone", () => {
    const t = connected();
    function Strip() {
      const gain = useControl(t.useParam("gain"));
      const bypass = useControl(t.useParam("bypass"));
      return (
        <div {...gain}>
          <button type="button" data-testid="inner" {...bypass} />
        </div>
      );
    }
    const view = render(<Strip />);
    fireEvent.contextMenu(view.getByTestId("inner"));
    expect(t.sent().filter((message) => message === "menu")).toHaveLength(1);
    expect(t.t.native.received.at(-1)).toMatchObject({ type: "menu", param: "bypass" });
  });

  test("a right-click ends the drag that its press began, as a Ctrl press does on macOS", () => {
    const { element, sent } = setup("gain");
    fireEvent.pointerDown(element, { ...pointer, ctrlKey: true, clientY: 100 });
    fireEvent.pointerMove(element, { ...pointer, ctrlKey: true, clientY: 90 });
    fireEvent.contextMenu(element, { ctrlKey: true });
    fireEvent.pointerMove(element, { ...pointer, ctrlKey: true, clientY: 60 });
    expect(sent()).toEqual(["gestureBegin", "set:0.55", "gestureEnd", "menu"]);
  });

  test("a page's listener that cancels every right-click, as a release build's does, still lets the menu open", () => {
    const cancel = (event: Event) => event.preventDefault();
    document.addEventListener("contextmenu", cancel, true);
    try {
      const { t, element } = setup("gain");
      fireEvent.contextMenu(element, { clientX: 3, clientY: 4 });
      expect(t.native.received.at(-1)).toMatchObject({ type: "menu", param: "gain", x: 3, y: 4 });
    } finally {
      document.removeEventListener("contextmenu", cancel, true);
    }
  });

  test("a switch's right-click opens its menu too, with no items of the page's", () => {
    const { t, element } = setup("bypass");
    fireEvent.contextMenu(element, { clientX: 5, clientY: 6 });
    expect(t.native.received.at(-1)).toEqual({ type: "menu", param: "bypass", x: 5, y: 6, items: [] });
  });
});
