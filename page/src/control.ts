// `useControl` turns the pointer, the keys and the wheel on an element that
// the page draws into the calls on `useParam`'s result. The page draws the
// control, and `useControl` returns the props for its element.

import {
  useCallback,
  useLayoutEffect,
  useRef,
  type FocusEvent,
  type HTMLAttributes,
  type KeyboardEvent,
  type PointerEvent,
  type Ref,
  type RefCallback,
  type RefObject,
} from "react";

import { position } from "./client";
import type { AnyParam, BoolParam } from "./hooks";

/** How `useControl` reads a drag, and the page's own ref for the element. */
export interface ControlOptions {
  /** The axis that a drag moves the value along, up or right being higher.
      "vertical" by default, as a knob turns. */
  drag?: "vertical" | "horizontal";
  /** How far the pointer moves, in CSS pixels, to cross the whole range. 200
      by default. Shift makes a drag ten times finer. */
  travel?: number;
  /** A ref of the page's own for the element, which `useControl` sets beside
      its own. A `ref` prop given after the spread would replace the one that
      adds the wheel. */
  ref?: Ref<HTMLElement>;
}

/** The props to spread on a control's element. */
export type ControlProps = HTMLAttributes<HTMLElement> & { ref: RefCallback<HTMLElement> };

/** Any parameter but a bool, which `useControl` makes a slider. */
type SliderParam = Exclude<AnyParam, BoolParam>;

const TRAVEL = 200;
/** How much finer a drag with Shift held is. */
const FINE = 10;
/** The steps that Page Up and Page Down move. */
const PAGE = 10;

/** The steps each key moves a slider. */
const KEY_STEPS: Readonly<Record<string, number>> = {
  ArrowUp: 1,
  ArrowRight: 1,
  ArrowDown: -1,
  ArrowLeft: -1,
  PageUp: PAGE,
  PageDown: -PAGE,
};

/** A drag in progress. */
interface Drag {
  pointer: number;
  /** The pointer's place along the axis when the drag started or Shift last
      changed. */
  from: number;
  /** The position then. */
  at: number;
  fine: boolean;
  /** The position last sent. */
  sent: number;
  /** Whether the drag's gesture is open. It opens at the first move, so a
      click opens none. */
  open: boolean;
}

/**
 * Returns the props that make an element of the page's own drawing a control
 * of `param`, which `useParam` returned. Spread them on the element. A prop
 * spread after them wins, but a ref goes in `options.ref`.
 *
 * A bool parameter is a switch. A click, Enter or Space turns it over, and on
 * a `button` the button's own click does it for Enter and Space. Any other
 * parameter is a slider:
 *
 * - A drag along `options.drag` moves it, with the pointer captured, and with
 *   Shift ten times finer. The gesture opens at the first move, so a click
 *   opens none, and it ends if the control unmounts or its parameter changes.
 * - The arrow keys move it by its own step (`param.step`), Page Up and Page
 *   Down by ten steps, and Home and End to its ends.
 * - The wheel moves it by one step for each wheel event.
 * - A double-click resets it (`param.reset`).
 * - The keys and the wheel do nothing during a drag.
 *
 * The element gets the ARIA role, state and name (the parameter's name), and
 * joins the tab order. A slider gets `touch-action: none`, so that a touch
 * drag doesn't scroll the page. The element keeps the keyboard from the host
 * only while it has the focus from the keyboard and no pointer has pressed it
 * since, so a click leaves the host's keys with the host, as a range input
 * does (`keys.ts`).
 *
 * ```tsx
 * const gain = useParam("gain");
 * const control = useControl(gain);
 * return <div className="knob" {...control}>{...the drawing}</div>;
 * ```
 */
export function useControl(param: AnyParam, options: ControlOptions = {}): ControlProps {
  const drag = useRef<Drag | null>(null);
  // The wheel's listener is added once, so it reads the newest `step`.
  const step = useRef(param.step);
  useLayoutEffect(() => {
    step.current = param.step;
  });

  const { onDragEnd } = param;
  useLayoutEffect(
    () => () => {
      if (drag.current?.open) onDragEnd();
      drag.current = null;
    },
    [param.id, onDragEnd],
  );

  const slider = param.kind !== "bool";
  const theirs = options.ref;
  // The wheel's listener can't be passive, because it stops the page
  // scrolling, and React adds wheel listeners as passive, so it is added here.
  const ref = useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      const detach = attach(theirs, element);
      if (!slider) return detach;
      element.style.touchAction = "none";
      const wheel = (event: WheelEvent) => {
        if (event.deltaY === 0 || drag.current) return;
        event.preventDefault();
        step.current(event.deltaY < 0 ? 1 : -1);
      };
      element.addEventListener("wheel", wheel, { passive: false });
      return () => {
        element.removeEventListener("wheel", wheel);
        detach();
      };
    },
    [slider, theirs],
  );

  const common = { ref, tabIndex: 0, "aria-label": param.name, onFocus: claimKeys, onBlur: releaseKeys };
  return param.kind === "bool"
    ? { ...common, ...switchProps(param) }
    : { ...common, ...sliderProps(param, drag, options) };
}

/** A switch's props: a click, Enter or Space turns it over. */
function switchProps(param: BoolParam): HTMLAttributes<HTMLElement> {
  const toggle = () => param.setOn(!param.on);
  return {
    role: "switch",
    "aria-checked": param.on,
    onPointerDown: releaseKeys,
    onClick: toggle,
    onKeyDown: (event) => {
      // On a button, Enter and Space make a click of their own.
      if (event.currentTarget.tagName === "BUTTON" || modified(event)) return;
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      toggle();
    },
  };
}

/** A slider's props: the drag, the keys and a double-click to reset. */
function sliderProps(
  param: SliderParam,
  drag: RefObject<Drag | null>,
  options: ControlOptions,
): HTMLAttributes<HTMLElement> {
  const axis = options.drag ?? "vertical";
  const travel = options.travel ?? TRAVEL;
  const along = (event: PointerEvent<HTMLElement>) => (axis === "vertical" ? -event.clientY : event.clientX);
  const end = () => {
    if (drag.current?.open) param.onDragEnd();
    drag.current = null;
  };
  const release = (event: PointerEvent<HTMLElement>) => {
    if (drag.current?.pointer === event.pointerId) end();
  };
  return {
    role: "slider",
    "aria-orientation": axis,
    "aria-valuemin": 0,
    "aria-valuemax": 1,
    "aria-valuenow": param.value,
    "aria-valuetext": param.text,
    onPointerDown: (event) => {
      releaseKeys(event);
      if (event.button !== 0) return;
      // A second pointer is ignored. A press of the same pointer means that
      // the drag's release went elsewhere, so that drag ends.
      if (drag.current) {
        if (drag.current.pointer !== event.pointerId) return;
        end();
      }
      event.currentTarget.setPointerCapture(event.pointerId);
      drag.current = {
        pointer: event.pointerId,
        from: along(event),
        at: param.value,
        fine: event.shiftKey,
        sent: param.value,
        open: false,
      };
    },
    onPointerMove: (event) => {
      const current = drag.current;
      if (current?.pointer !== event.pointerId) return;
      // A move with no button down comes after a release that went
      // elsewhere.
      if (event.buttons === 0) {
        end();
        return;
      }
      // Shift pressed or let go mid-drag moves on from where the drag is.
      if (event.shiftKey !== current.fine) {
        current.from = along(event);
        current.at = current.sent;
        current.fine = event.shiftKey;
        return;
      }
      const pixels = current.fine ? travel * FINE : travel;
      const moved = position(current.at + (along(event) - current.from) / pixels);
      if (moved === undefined || moved === current.sent) return;
      if (!current.open) {
        current.open = true;
        param.onDragStart();
      }
      current.sent = moved;
      param.onDrag(moved);
    },
    onPointerUp: release,
    onPointerCancel: release,
    onLostPointerCapture: release,
    onKeyDown: (event) => {
      if (drag.current || modified(event)) return;
      const steps = KEY_STEPS[event.key];
      if (steps !== undefined) param.step(steps);
      else if (event.key === "Home") param.setValue(0);
      else if (event.key === "End") param.setValue(1);
      else return;
      event.preventDefault();
    },
    onDoubleClick: () => param.reset(),
  };
}

/** Sets the page's own `ref` to `element`, and returns what clears it. */
function attach(ref: Ref<HTMLElement> | undefined, element: HTMLElement): () => void {
  if (typeof ref === "function") {
    const cleanup = ref(element);
    return typeof cleanup === "function" ? cleanup : () => ref(null);
  }
  if (!ref) return () => {};
  ref.current = element;
  return () => {
    ref.current = null;
  };
}

/** Whether a key comes with a modifier that a shortcut uses, which the control
    leaves alone. */
function modified(event: KeyboardEvent<HTMLElement>): boolean {
  return event.altKey || event.ctrlKey || event.metaKey;
}

/** Marks the control as needing keys (`keys.ts`) when it has the focus from
    the keyboard, which `:focus-visible` matches. */
function claimKeys(event: FocusEvent<HTMLElement>): void {
  event.currentTarget.toggleAttribute("data-hapto-keys", event.currentTarget.matches(":focus-visible"));
}

/** Leaves the keys with the host: after a blur, or a press of a pointer. */
function releaseKeys(event: FocusEvent<HTMLElement> | PointerEvent<HTMLElement>): void {
  event.currentTarget.removeAttribute("data-hapto-keys");
}
