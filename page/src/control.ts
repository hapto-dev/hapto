// `useControl` turns the pointer, the keys and the wheel on an element that
// the page draws into the calls on `useParam`'s result. The page draws the
// control, and `useControl` returns the props for its element.

import {
  useCallback,
  useLayoutEffect,
  useRef,
  type DragEvent,
  type FocusEvent,
  type HTMLAttributes,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type Ref,
  type RefCallback,
  type RefObject,
} from "react";

import { position } from "./client";
import type { AnyParam, BoolParam } from "./hooks";
import type { ParamMenuItem } from "./menu";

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
  /** The page's own items in the parameter's menu, which a right-click
      opens, after Learn and Forget. */
  menu?: readonly ParamMenuItem[];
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
/** How long the wheel is quiet, in milliseconds, before its gesture ends. A
    wheel has no event for its end. */
const WHEEL_QUIET = 300;

/** The right-clicks that a control has opened a menu for, so a control
    around it opens none. */
const opened = new WeakSet<Event>();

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

/** A gesture of steps in progress, from the keys and the wheel. */
interface Steps {
  /** The keys that step and are down, each by its place on the keyboard
      (`heldKey`). */
  keys: Set<string>;
  /** The timer that ends the wheel's part, while the wheel isn't quiet. */
  quiet: ReturnType<typeof setTimeout> | undefined;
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
 * - The steps of a held key and of a run of wheel events are one gesture, so
 *   one undo step. It opens at the first step. It ends when every key that
 *   steps is released and the wheel has been quiet for 300 ms, or at once
 *   when the control loses the focus, a pointer presses it, it unmounts or
 *   its parameter changes. The returned `onKeyUp` and `onBlur` end it, so a
 *   handler of the page's own for either one calls the returned one.
 * - The keys and the wheel do nothing during a drag.
 *
 * A right-click, or the keyboard's menu key, opens the parameter's menu at
 * the point that the browser gives, as `openMenu` does, with the page's own
 * `options.menu` after Learn and Forget. A control inside another opens its
 * own menu alone, and a right-click ends a drag that its press began, as a
 * press with Ctrl held does on macOS. A page that draws its own menu passes
 * its own `onContextMenu` after the spread, and reads the native side's
 * items from `listMenu`.
 *
 * Two controls of one parameter each take a `useParam` of their own, because
 * one result has one gesture, which the first control to end would close.
 *
 * The element gets the ARIA role, state and name (the parameter's name), and
 * joins the tab order. A slider gets `touch-action: none`, so that a touch
 * drag doesn't scroll the page, and its drag selects none of the page's text,
 * with no CSS for that on the page. The browser's own drag, of a picture or of
 * selected text, would take the pointer away from the control, so the element
 * stops it and its text can't be selected. The element keeps the keyboard from
 * the host only while it has the focus from the keyboard and no pointer has
 * pressed it since, so a click leaves the host's keys with the host, as a range
 * input does (`keys.ts`).
 *
 * ```tsx
 * const gain = useParam("gain");
 * const control = useControl(gain);
 * return <div className="knob" {...control}>{...the drawing}</div>;
 * ```
 */
export function useControl(param: AnyParam, options: ControlOptions = {}): ControlProps {
  const drag = useRef<Drag | null>(null);
  const steps = useRef<Steps | null>(null);
  // The wheel's listener is added once and its timer ends later, so both read
  // the newest parameter.
  const latest = useRef(param);
  useLayoutEffect(() => {
    latest.current = param;
  });

  const { onDragEnd } = param;
  useLayoutEffect(
    () => () => {
      if (drag.current?.open) onDragEnd();
      drag.current = null;
      endSteps(steps, onDragEnd);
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
      // The prefixed name, which WebKit needs and Chromium reads too.
      element.style.setProperty("-webkit-user-select", "none");
      if (!slider) return detach;
      element.style.touchAction = "none";
      // The CSS `user-select: none` isn't enough, because in WebKit a drag that
      // begins on such an element still selects the text that it passes. The
      // event goes to the element under the pointer, so the document hears it.
      // An element that left the page during its drag has lost the pointer.
      const select = (event: Event) => {
        const current = drag.current;
        if (current && element.hasPointerCapture(current.pointer)) event.preventDefault();
      };
      const page = element.ownerDocument;
      page.addEventListener("selectstart", select);
      const wheel = (event: WheelEvent) => {
        if (event.deltaY === 0 || drag.current) return;
        event.preventDefault();
        const run = openSteps(steps, latest.current);
        clearTimeout(run.quiet);
        run.quiet = setTimeout(() => {
          run.quiet = undefined;
          settleSteps(steps, latest.current);
        }, WHEEL_QUIET);
        latest.current.step(event.deltaY < 0 ? 1 : -1);
      };
      element.addEventListener("wheel", wheel, { passive: false });
      return () => {
        page.removeEventListener("selectstart", select);
        element.removeEventListener("wheel", wheel);
        detach();
      };
    },
    [slider, theirs],
  );

  const { openMenu } = param;
  const menu = options.menu;
  const onContextMenu = (event: MouseEvent<HTMLElement>) => {
    // A control inside another opens its own menu alone. The event's
    // `defaultPrevented` can't tell, because a page's own listener, as a
    // release build's on macOS and Linux, may cancel every right-click.
    if (opened.has(event.nativeEvent)) return;
    opened.add(event.nativeEvent);
    event.preventDefault();
    // On macOS a press with Ctrl held is a right-click, which comes after
    // the press, so a drag that the press began ends here.
    if (drag.current?.open) onDragEnd();
    drag.current = null;
    endSteps(steps, onDragEnd);
    openMenu(event.clientX, event.clientY, menu);
  };
  const common = {
    ref,
    tabIndex: 0,
    "aria-label": param.name,
    onFocus: claimKeys,
    onBlur: releaseKeys,
    onContextMenu,
    onDragStart: (event: DragEvent<HTMLElement>) => event.preventDefault(),
  };
  return param.kind === "bool"
    ? { ...common, ...switchProps(param) }
    : { ...common, ...sliderProps(param, drag, steps, options) };
}

/** Returns the gesture of steps, which it opens on `param` if none is open. */
function openSteps(steps: RefObject<Steps | null>, param: AnyParam): Steps {
  if (!steps.current) {
    steps.current = { keys: new Set(), quiet: undefined };
    param.onDragStart();
  }
  return steps.current;
}

/** Ends the gesture of steps once no key is held and the wheel is quiet. */
function settleSteps(steps: RefObject<Steps | null>, param: AnyParam): void {
  const open = steps.current;
  if (!open || open.keys.size > 0 || open.quiet !== undefined) return;
  steps.current = null;
  param.onDragEnd();
}

/** Ends the gesture of steps now, whatever is held, with `onDragEnd`. */
function endSteps(steps: RefObject<Steps | null>, onDragEnd: () => void): void {
  if (!steps.current) return;
  clearTimeout(steps.current.quiet);
  steps.current = null;
  onDragEnd();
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
  steps: RefObject<Steps | null>,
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
      endSteps(steps, param.onDragEnd);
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
      const count = KEY_STEPS[event.key];
      if (count !== undefined) {
        // The key repeats while it is held, and the gesture stays open until
        // its release.
        openSteps(steps, param).keys.add(heldKey(event));
        param.step(count);
      } else if (event.key === "Home") param.setValue(0);
      else if (event.key === "End") param.setValue(1);
      else return;
      event.preventDefault();
    },
    onKeyUp: (event) => {
      if (steps.current?.keys.delete(heldKey(event))) settleSteps(steps, param);
    },
    // A release that follows a blur goes elsewhere.
    onBlur: (event) => {
      releaseKeys(event);
      endSteps(steps, param.onDragEnd);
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

/** The name a held key is kept under: its place on the keyboard, because a
    key's `key` can differ between its press and its release, as a numeric
    pad's arrow does when Shift is let go first. An event with no `code` goes
    by its `key`. */
function heldKey(event: KeyboardEvent<HTMLElement>): string {
  return event.code || event.key;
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
