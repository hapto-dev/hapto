// The dev host's settings page (crates/standalone/src/dev_host/settings.html)
// and its MIDI-CI tab, driven with the fixture that the Rust side checks
// against what it writes and reads (crates/standalone/tests/fixtures/
// midi_ci_tab.json): what the tab draws, its Property Exchange resources
// among it, what its buttons post, and when its buttons are off.

import { readFileSync } from "node:fs";
import { join } from "node:path";

import { beforeEach, describe, expect, test } from "vitest";

import fixture from "../../crates/standalone/tests/fixtures/midi_ci_tab.json";

// Vitest runs in page/, as the page lane does.
const html = readFileSync(join(process.cwd(), "../crates/standalone/src/dev_host/settings.html"), "utf8");
const script = /<script>([\s\S]*?)<\/script>/.exec(html)?.[1] ?? "";
const body = /<body>([\s\S]*)<\/body>/.exec(html)?.[1]?.replace(/<script>[\s\S]*?<\/script>/, "") ?? "";
const head = /<head>([\s\S]*)<\/head>/.exec(html)?.[1] ?? "";

type State = typeof fixture.state;
type Page = Window & {
  ipc: { postMessage: (text: string) => void };
  update: (state: unknown) => void;
};

const page = window as unknown as Page;
let posted: unknown[] = [];

const $ = (id: string): HTMLElement => {
  const node = document.getElementById(id);
  if (node === null) throw new Error(`no #${id}`);
  return node;
};

// Loads the page afresh, as the WebView does, and returns what it posted.
beforeEach(() => {
  posted = [];
  document.head.innerHTML = head;
  document.body.innerHTML = body;
  page.ipc = { postMessage: (text) => posted.push(JSON.parse(text)) };
  new Function(script)();
});

const update = (state: State, midiCi: unknown = state.midiCi) =>
  page.update({ ...state, midiCi });

// The labels and values of the tab's facts, in order.
const facts = () => [...$("ci-facts").children].map((node) => node.textContent);

describe("the dev host's MIDI-CI tab", () => {
  test("draws the plugin, its profiles, the details, the suite's checks and the log", () => {
    update(fixture.state);
    const ci = fixture.state.midiCi;
    const facts = [...$("ci-facts").children].map((node) => node.textContent);
    expect(facts[0]).toBe("Identity");
    expect(facts.join(" ")).toContain(`MUID ${ci.found.muid}`);
    const rows = [...$("ci-profiles").querySelectorAll("tbody tr")];
    expect(rows.map((row) => row.children[1]?.textContent)).toEqual(ci.profiles.map((row) => row.profile));
    expect($("ci-details").hidden).toBe(false);
    expect($("ci-details").textContent).toContain(ci.details.text);
    expect($("ci-results").querySelectorAll("tbody tr")).toHaveLength(ci.results.checks.length);
    expect($("ci-log").children).toHaveLength(ci.log.length);
    // Each row's buttons say which row they act on.
    const turn = rows[0]?.querySelector("button");
    expect(turn?.getAttribute("aria-label")).toBe(
      `${ci.profiles[0]?.on ? "Turn off" : "Turn on"} ${ci.profiles[0]?.profile} at ${ci.profiles[0]?.where}`,
    );
  });

  test("draws the plugin's resources and the last one that the tab got", () => {
    update(fixture.state);
    const properties = fixture.state.midiCi.properties;
    expect(facts()).toContain("Property Exchange");
    const rows = [...$("ci-resource-list").querySelectorAll("tbody tr")];
    expect(rows.map((row) => row.children[0]?.textContent)).toEqual(
      properties.resources.map((row) => row.resource),
    );
    // A resource that can't be subscribed to has a Get alone.
    expect(rows.map((row) => row.querySelectorAll("button").length)).toEqual([1, 2]);
    expect(rows[1]?.querySelectorAll("button")[1]?.textContent).toBe("End subscription");
    expect($("ci-shown").hidden).toBe(false);
    expect($("ci-shown").textContent).toBe(properties.shown.text);
    expect($("ci-shown-facts").textContent).toContain(properties.shown.resource);
    update(fixture.state, fixture.vst3);
    expect($("ci-shown").hidden).toBe(true);
    expect($("ci-resource-list").textContent).toContain("Discover the plugin");
  });

  test("posts what the Rust side reads", () => {
    update(fixture.state);
    posted = [];
    const rows = [...$("ci-profiles").querySelectorAll("tbody tr")];
    $("ci-discover").click();
    $("ci-inquire").click();
    $("ci-suite").click();
    $("ci-report").click();
    rows[0]?.querySelectorAll("button")[0]?.dispatchEvent(new MouseEvent("click"));
    rows[1]?.querySelectorAll("button")[1]?.dispatchEvent(new MouseEvent("click"));
    const resources = [...$("ci-resource-list").querySelectorAll("tbody tr")];
    $("ci-resources").click();
    resources[0]?.querySelectorAll("button")[0]?.dispatchEvent(new MouseEvent("click"));
    resources[1]?.querySelectorAll("button")[1]?.dispatchEvent(new MouseEvent("click"));
    const posts = fixture.posts;
    expect(posted).toEqual([
      posts.discover, posts.inquire, posts.suite, posts.report, posts.turn, posts.details,
      posts.resources, posts.get, posts.subscribe,
    ]);
  });

  test("keeps its buttons off while busy, while stopped, in VST3, and Report for a plugin that reports nothing", () => {
    update(fixture.state);
    expect(($("ci-discover") as HTMLButtonElement).disabled).toBe(false);
    update(fixture.state, { ...fixture.state.midiCi, busy: true });
    expect(($("ci-discover") as HTMLButtonElement).disabled).toBe(true);
    const resourceButtons = [...$("ci-resource-list").querySelectorAll("button")];
    expect(resourceButtons.every((button) => (button as HTMLButtonElement).disabled)).toBe(true);
    // Report waits for a plugin that announces Process Inquiry.
    expect(($("ci-report") as HTMLButtonElement).disabled).toBe(true);
    update(fixture.state);
    expect(($("ci-report") as HTMLButtonElement).disabled).toBe(false);
    const found = { ...fixture.state.midiCi.found, report: false };
    update(fixture.state, { ...fixture.state.midiCi, found });
    expect(($("ci-report") as HTMLButtonElement).disabled).toBe(true);
    expect(($("ci-inquire") as HTMLButtonElement).disabled).toBe(false);
    update(fixture.state);
    // An update without the tab's state keeps the tab, and stopped
    // processing turns its buttons off.
    page.update({ ...fixture.state, audio: { ...fixture.state.audio, processing: false }, midiCi: null });
    expect($("ci-profiles").querySelectorAll("tbody tr")).toHaveLength(fixture.state.midiCi.profiles.length);
    expect(($("ci-discover") as HTMLButtonElement).disabled).toBe(true);
    update(fixture.state, fixture.vst3);
    expect($("ci-why").textContent).toBe(fixture.vst3.why);
    for (const id of ["ci-discover", "ci-inquire", "ci-suite", "ci-report", "ci-resources"]) {
      expect(($(id) as HTMLButtonElement).disabled).toBe(true);
    }
  });

  test("keeps a row button's focus when the tab is drawn again", () => {
    update(fixture.state);
    $("nav-midici").click();
    const button = $("ci-profiles").querySelector("button");
    button?.focus();
    const key = button?.dataset["key"];
    expect(key).toBeDefined();
    expect(document.activeElement).toBe(button);
    update(fixture.state, { ...fixture.state.midiCi, log: [] });
    expect((document.activeElement as HTMLElement | null)?.dataset["key"]).toBe(key);
  });
});
