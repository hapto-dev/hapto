// The gain's page: a slider on the gain, which drags it as a user would, a
// field for the plugin's label, a value the plugin binds, a button that arms
// MIDI learn on the gain, and the plugin's version, through a command.

import { StrictMode, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { createClient, createHooks, webviewTransport } from "@hapto/page";

import type { Params } from "./generated/params";
import "./styles.css";

/** The commands that `Gain::editor` in `examples/gain/src/lib.rs` adds. */
interface Commands {
  version: { args: void; returns: string };
  learn: { args: void; returns: null };
}

/** The values that `Gain::editor` in `examples/gain/src/lib.rs` binds. */
interface Values {
  label: string;
  learn: "off" | "armed" | "learned";
}

const client = createClient(webviewTransport());
const { useParam, useValue, useCommand } = createHooks<Params, Record<string, never>, Commands, Values>(client);

function GainSlider() {
  const gain = useParam("gain");
  return (
    <label className="row">
      <span className="name">Gain</span>
      <input
        type="range"
        min={0}
        max={1}
        step={0.001}
        value={gain.value}
        onPointerDown={gain.onDragStart}
        onChange={(event) => gain.onDrag(event.currentTarget.valueAsNumber)}
        onPointerUp={gain.onDragEnd}
        onPointerCancel={gain.onDragEnd}
      />
      <output>{gain.text}</output>
    </label>
  );
}

function LabelField() {
  const label = useValue("label");
  // The text the user is typing, from their first key until the field loses
  // the focus; null otherwise, when the field shows the label as the plugin
  // holds it, so a load or an undo shows at once.
  const [draft, setDraft] = useState<string | null>(null);
  // Set by Escape, so the blur it causes drops the draft.
  const dropping = useRef(false);
  // Stores only text that differs from the label, so a click into the field
  // and out stores nothing.
  const commit = () => {
    if (!dropping.current && draft !== null && draft !== label.value) label.set(draft);
    dropping.current = false;
    setDraft(null);
  };
  return (
    <label className="row">
      <span className="name">Label</span>
      <input
        type="text"
        value={draft ?? label.value ?? ""}
        onChange={(event) => setDraft(event.currentTarget.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          // Enter ends the edit and the blur stores it, once; Escape ends it
          // and drops it. Neither while an input method composes, where Enter
          // picks the text being composed and Escape cancels it.
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Escape") dropping.current = true;
          if (event.key === "Enter" || event.key === "Escape") event.currentTarget.blur();
        }}
      />
    </label>
  );
}

/** What the page says of the gain's MIDI learn, as the plugin reports it. */
const LEARN_SAYS = {
  off: "No controller drives the gain",
  armed: "Move a controller on your MIDI device",
  learned: "A controller drives the gain",
} as const;

/** MIDI learn on the gain: the button arms it, and the next controller moved
 * drives the gain. */
function LearnButton() {
  const state = useValue("learn").value ?? "off";
  const { run } = useCommand("learn");
  return (
    <div className="row">
      <span className="name">MIDI</span>
      <span className="note">{LEARN_SAYS[state]}</span>
      <button type="button" disabled={state === "armed"} onClick={() => run().catch(() => {})}>
        Learn
      </button>
    </div>
  );
}

function Version() {
  const { run, data } = useCommand("version");
  useEffect(() => {
    run().catch(() => {});
  }, [run]);
  return <span className="version">{data === undefined ? "" : `v${data}`}</span>;
}

function Gain() {
  const failure = useParam("gain").failure;
  if (failure) return <p className="failure">{failure.message}</p>;
  return (
    <main>
      <header>
        <h1>Hapto Example Gain</h1>
        <Version />
      </header>
      <GainSlider />
      <LabelField />
      <LearnButton />
    </main>
  );
}

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Gain />
    </StrictMode>,
  );
}
