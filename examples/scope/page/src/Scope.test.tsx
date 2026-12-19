// The scope's page on a fake of the plugin's window.

import { act, cleanup, render, screen } from "@testing-library/react";
import { clearMocks, mockWebView } from "@hapto/page/mocks";
import { afterEach, expect, test } from "vitest";

import { Scope } from "./Scope";

afterEach(() => {
  cleanup();
  clearMocks();
});

/** The points of the line that the page draws. */
const line = () =>
  screen.getByRole("img", { name: "The last samples that played" }).querySelector("polyline")?.getAttribute("points");

test("draws the trace that the plugin sends, from the oldest point to the newest", () => {
  const plugin = mockWebView({ values: { trace: [0, 0.5, -1] } });
  render(<Scope />);
  expect(line()).toBe("0,1 1,0.5 2,2");
  act(() => plugin.value("trace", [2, -0.25]));
  expect(line()).toBe("0,0 1,1.25");
});

test("draws no line for a plugin that hasn't sent its trace", () => {
  mockWebView();
  render(<Scope />);
  expect(line()).toBe("");
});
