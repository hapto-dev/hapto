// The gain's page on a fake of the plugin's window.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { NativeEnd } from "@hapto/page";
import { clearMocks, mockWebView, type MockOptions } from "@hapto/page/mocks";
import { afterEach, expect, test } from "vitest";

import { Gain } from "./Gain";

afterEach(() => {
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
function labelsSent(plugin: NativeEnd): unknown[] {
  return plugin.received.flatMap((message) => (message.type === "setValue" ? [message.value] : []));
}

const labelField = () => screen.getByRole("textbox", { name: "Label" });

test("shows the gain, the label and the plugin's version", async () => {
  await renderGain({ params: { gain: { normalized: 0.5, text: "-24.0 dB" } }, values: { label: "Lead" } });
  expect(screen.getByText("-24.0 dB")).toBeTruthy();
  expect(labelField()).toHaveProperty("value", "Lead");
});

test("Learn calls the plugin's command, and shows the state that the plugin reports", async () => {
  const { plugin, commands } = await renderGain({ values: { learn: "off" } });
  const learn = screen.getByRole("button", { name: "Learn" });
  fireEvent.click(learn);
  await waitFor(() => expect(commands).toContain("learn_gain"));
  act(() => plugin.send({ type: "value", state: { key: "learn", value: "armed" } }));
  expect(learn).toHaveProperty("disabled", true);
  expect(screen.getByText("Move a controller on your MIDI device")).toBeTruthy();
});

test("a renamed label goes to the plugin once the field loses the focus, then shows the plugin's", async () => {
  const { plugin } = await renderGain({ values: { label: "Lead" } });
  fireEvent.change(labelField(), { target: { value: "Bass" } });
  expect(labelsSent(plugin)).toEqual([]);
  fireEvent.blur(labelField());
  expect(labelsSent(plugin)).toEqual(["Bass"]);
  act(() => plugin.send({ type: "value", state: { key: "label", value: "Bass 2" } }));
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
