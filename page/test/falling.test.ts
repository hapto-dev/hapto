// What a meter shows as its level moves, on a clock that the test drives.

import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { useFalling } from "../src/falling";

/** How fast the tests' meter falls, in dB a second. */
const RATE = 24;

/** How far it falls in two frames. It starts to fall at the first frame after
    its level does, and was last drawn at the one before the test looks. */
const CLOSE = (RATE * 32) / 1000;

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** A meter that shows `level`, and the number of times that it rendered. */
function meter(level: number) {
  let renders = 0;
  const hook = renderHook(
    ({ level }) => {
      renders += 1;
      return useFalling(level, RATE);
    },
    { initialProps: { level } },
  );
  return {
    shown: () => hook.result.current,
    to: (level: number) => hook.rerender({ level }),
    unmount: hook.unmount,
    renders: () => renders,
  };
}

/** Lets `milliseconds` pass, with a frame about every 16 of them. */
function wait(milliseconds: number): void {
  act(() => vi.advanceTimersByTime(milliseconds));
}

describe("useFalling", () => {
  test("shows a higher level at once", () => {
    const m = meter(-60);
    m.to(-6);
    expect(m.shown()).toBe(-6);
    expect(vi.getTimerCount()).toBe(0);
  });

  test("falls to a lower level at the rate, though no other level arrives", () => {
    const m = meter(0);
    m.to(-60);
    expect(m.shown()).toBe(0);
    wait(500);
    expect(Math.abs(m.shown() - -12)).toBeLessThan(CLOSE);
    wait(1000);
    expect(Math.abs(m.shown() - -36)).toBeLessThan(CLOSE);
  });

  test("stops drawing once it arrives", () => {
    const m = meter(0);
    m.to(-12);
    wait(1000);
    expect(m.shown()).toBe(-12);
    expect(vi.getTimerCount()).toBe(0);
    const renders = m.renders();
    wait(1000);
    expect(m.renders()).toBe(renders);
  });

  test("falls at the rate while its level changes faster than frames are drawn", () => {
    const m = meter(0);
    for (let elapsed = 0; elapsed < 500; elapsed += 10) {
      m.to(-50 - (elapsed % 7));
      wait(10);
    }
    expect(Math.abs(m.shown() - -12)).toBeLessThan(CLOSE);
  });

  test("rises at once from a fall, and falls again from there", () => {
    const m = meter(0);
    m.to(-60);
    wait(500);
    m.to(-6);
    expect(m.shown()).toBe(-6);
    expect(vi.getTimerCount()).toBe(0);
    // The time that it stood still is no part of the next fall.
    wait(2000);
    m.to(-60);
    wait(500);
    expect(Math.abs(m.shown() - -18)).toBeLessThan(CLOSE);
  });

  test("shows a level that isn't finite at once, and any level after it", () => {
    const m = meter(0);
    for (const level of [-Infinity, -6, NaN, -12, Infinity, -18]) {
      m.to(level);
      expect(m.shown()).toBe(level);
      expect(vi.getTimerCount()).toBe(0);
    }
  });

  test("draws nothing once its component is gone", () => {
    const m = meter(0);
    m.to(-60);
    expect(vi.getTimerCount()).toBe(1);
    m.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
