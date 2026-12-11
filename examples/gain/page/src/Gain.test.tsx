// The gain's page on a fake of the plugin's window.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { clearMocks, mockWebView, type MockOptions, type MockWebView } from "@hapto/page/mocks";
import { afterEach, expect, test, vi } from "vitest";

import { Gain } from "./Gain";

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  clearMocks();
});

/** Fakes the plugin with the parameters and values in `options`, renders the
    page, and waits for the version, which the page requests with the
    `version` command as it mounts. Returns the fake's end and the name of
    each command that the page calls. */
async function renderGain(options: Pick<MockOptions, "params" | "values">) {
  const commands: string[] = [];
  const plugin = mockWebView({
    ...options,
    invoke(command) {
      commands.push(command);
      return command === "version" ? "1.2.0" : null;
    },
  });
  render(<Gain />);
  await screen.findByText("v1.2.0");
  return { plugin, commands };
}

/** The labels that the page has sent the plugin, oldest first. */
function labelsSent(plugin: MockWebView): unknown[] {
  return plugin.received.flatMap((message) => (message.type === "setValue" ? [message.value] : []));
}

const labelField = () => screen.getByRole("textbox", { name: "Label" });

test("shows the gain, the label and the plugin's version", async () => {
  await renderGain({ params: { gain: { normalized: 0.5, text: "-24.0 dB" } }, values: { label: "Lead" } });
  expect(screen.getByText("-24.0 dB")).toBeTruthy();
  expect(labelField()).toHaveProperty("value", "Lead");
});

/** The level that each bar of the meter shows, in dB, left then right. */
const levels = () => ["Left", "Right"].map((name) => screen.getByRole<HTMLMeterElement>("meter", { name }).value);

test("the meter shows the output's level in each channel, from -60 dB to full scale", async () => {
  const { plugin } = await renderGain({ values: { level: [0.1, 0] } });
  expect(levels()).toEqual([-20, -60]);
  act(() => plugin.value("level", [2, 0.1]));
  expect(levels()).toEqual([0, -20]);
});

test("the meter falls to a lower level, though the plugin sends it once", async () => {
  const { plugin } = await renderGain({ values: { level: [1, 1] } });
  vi.useFakeTimers();
  act(() => plugin.value("level", [0, 0.1]));
  expect(levels()).toEqual([0, 0]);
  act(() => vi.advanceTimersByTime(500));
  for (const level of levels()) expect(level).toBeCloseTo(-12, 0);
  act(() => vi.advanceTimersByTime(3000));
  expect(levels()).toEqual([-60, -20]);
});

test("the meter shows silence for a plugin that hasn't sent its level", async () => {
  await renderGain({});
  expect(levels()).toEqual([-60, -60]);
});

test("Learn arms learn on the gain, and shows the state that the plugin reports", async () => {
  const { plugin } = await renderGain({ params: { gain: { normalized: 0.5, text: "-24.0 dB" } } });
  const learn = screen.getByRole("button", { name: "Learn" });
  fireEvent.click(learn);
  expect(plugin.received).toContainEqual({ type: "learn", param: "gain" });
  act(() => plugin.param("gain", { normalized: 0.5, text: "-24.0 dB", learn: "armed" }));
  expect(learn).toHaveProperty("disabled", true);
  expect(screen.getByText("Move a controller on your MIDI device")).toBeTruthy();
});

test("shows which controller drives the gain", async () => {
  const gain = { normalized: 0.5, text: "-24.0 dB" };
  const { plugin } = await renderGain({ params: { gain: { ...gain, controller: "CC 20 on channel 2" } } });
  expect(screen.getByText("CC 20 on channel 2 drives the gain")).toBeTruthy();
  act(() => plugin.param("gain", gain));
  expect(screen.getByText("No controller drives the gain")).toBeTruthy();
});

test("Learn is off where learn can't drive the gain", async () => {
  await renderGain({ params: { gain: { normalized: 0.5, text: "-24.0 dB", learn: "unavailable" } } });
  expect(screen.getByRole("button", { name: "Learn" })).toHaveProperty("disabled", true);
  expect(screen.getByText("MIDI learn can't drive the gain")).toBeTruthy();
});

test("a right-click on the gain opens its menu, whose Reset resets the gain", async () => {
  const plugin = mockWebView({
    params: { gain: { normalized: 0.5, text: "-24.0 dB" } },
    invoke: () => "1.2.0",
    menu: (param, items) => (param === "gain" && items.length === 1 ? "Reset" : undefined),
  });
  render(<Gain />);
  await screen.findByText("v1.2.0");
  fireEvent.contextMenu(screen.getByRole("slider", { name: "Gain" }), { clientX: 10, clientY: 20 });
  expect(plugin.received).toContainEqual(expect.objectContaining({ type: "menu", param: "gain", x: 10, y: 20 }));
  expect(plugin.received).toContainEqual({ type: "reset", param: "gain" });
});

test("a renamed label goes to the plugin once the field loses the focus, then shows the plugin's", async () => {
  const { plugin } = await renderGain({ values: { label: "Lead" } });
  fireEvent.change(labelField(), { target: { value: "Bass" } });
  expect(labelsSent(plugin)).toEqual([]);
  fireEvent.blur(labelField());
  expect(labelsSent(plugin)).toEqual(["Bass"]);
  act(() => plugin.value("label", "Bass 2"));
  expect(labelField()).toHaveProperty("value", "Bass 2");
});

test("Enter stores the label being typed, once", async () => {
  const { plugin } = await renderGain({ values: { label: "Lead" } });
  labelField().focus();
  fireEvent.change(labelField(), { target: { value: "Bass" } });
  fireEvent.keyDown(labelField(), { key: "Enter" });
  expect(labelsSent(plugin)).toEqual(["Bass"]);
  expect(document.activeElement).not.toBe(labelField());
});

test("Escape drops the label being typed", async () => {
  const { plugin } = await renderGain({ values: { label: "Lead" } });
  labelField().focus();
  fireEvent.change(labelField(), { target: { value: "Bass" } });
  fireEvent.keyDown(labelField(), { key: "Escape" });
  expect(labelsSent(plugin)).toEqual([]);
  expect(labelField()).toHaveProperty("value", "Lead");
});

test("a label typed back to the plugin's stores nothing", async () => {
  const { plugin } = await renderGain({ values: { label: "Lead" } });
  fireEvent.change(labelField(), { target: { value: "Bass" } });
  fireEvent.change(labelField(), { target: { value: "Lead" } });
  fireEvent.blur(labelField());
  expect(labelsSent(plugin)).toEqual([]);
});

test("Enter while an input method composes keeps the text being typed", async () => {
  const { plugin } = await renderGain({ values: { label: "Lead" } });
  labelField().focus();
  fireEvent.change(labelField(), { target: { value: "Bass" } });
  fireEvent.keyDown(labelField(), { key: "Enter", isComposing: true });
  expect(labelsSent(plugin)).toEqual([]);
  expect(document.activeElement).toBe(labelField());
});
