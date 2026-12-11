// The gain's page: a slider on the gain, which drags it as a user would and
// whose right-click opens the gain's menu, a meter of the output's level,
// which the plugin's processor writes, a field for the plugin's label, a value
// the plugin binds, a button that arms MIDI learn on the gain, and the
// plugin's version, through the plugin's command.

import { useEffect, useRef, useState } from "react";
import { useControl, useFalling } from "@hapto/page";

import { useCommand, useParam, useValue } from "./generated/hapto";

/** The slider's width in pixels, which a drag crosses to move the gain from
    end to end, so the fill follows the pointer. */
const TRACK = 200;

function GainSlider() {
  const gain = useParam("gain");
  // A horizontal drag along the track, the keys and the wheel move the gain,
  // as `useControl` says, by the gain's own step. A right-click opens the
  // gain's menu, with Learn and Forget, then the page's own Reset.
  const control = useControl(gain, {
    drag: "horizontal",
    travel: TRACK,
    menu: [{ text: "Reset", action: gain.reset }],
  });
  return (
    <div className="row">
      <span className="name">{gain.name}</span>
      <div className="slider" style={{ width: TRACK }} {...control}>
        <div className="fill" style={{ width: `${gain.value * 100}%` }} />
      </div>
      <output>{gain.text}</output>
    </div>
  );
}

/** One channel of the meter, in dB, which falls by 24 dB a second. */
function Bar({ name, peak }: { name: string; peak: number }) {
  const decibels = useFalling(Math.max(-60, 20 * Math.log10(peak)), 24);
  return <meter aria-label={name} min={-60} max={0} value={decibels} />;
}

/** The output's peak level, with a bar for each channel. */
function LevelMeter() {
  const level = useValue("level");
  const [left, right] = level.value ?? [0, 0];
  return (
    <div className="row">
      <span className="name">Level</span>
      <div className="meter">
        <Bar name="Left" peak={left} />
        <Bar name="Right" peak={right} />
      </div>
    </div>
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

/** What the page says in each state of the gain's MIDI learn but "learned",
    in which it names the controller. */
const LEARN_SAYS = {
  off: "No controller drives the gain",
  armed: "Move a controller on your MIDI device",
  unavailable: "MIDI learn can't drive the gain",
} as const;

/** MIDI learn on the gain: the button arms it, and the next controller moved
 * drives the gain. */
function LearnButton() {
  const gain = useParam("gain");
  // Learn can be armed while it isn't already, where it can drive the gain.
  const armable = gain.learn === "off" || gain.learn === "learned";
  const says = gain.learn === "learned" ? `${gain.controller} drives the gain` : LEARN_SAYS[gain.learn];
  return (
    <div className="row">
      <span className="name">MIDI</span>
      <span className="note">{says}</span>
      <button type="button" disabled={!armable} onClick={gain.learnController}>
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

export function Gain() {
  const failure = useParam("gain").failure;
  if (failure) return <p className="failure">{failure.message}</p>;
  return (
    <main>
      <header>
        <h1>Hapto Example Gain</h1>
        <Version />
      </header>
      <GainSlider />
      <LevelMeter />
      <LabelField />
      <LearnButton />
    </main>
  );
}
