// Checked by `tsc` (npm run typecheck), and never run or built. The check
// fails when a line below an expected error stops being an error. These lines
// check that the generated bindings type each hook by the plugin's code, so a
// page that still names a parameter, command or value that the plugin renamed
// fails its type check.

import { useCommand, useParam, useValue } from "./generated/hapto";

export function typeChecks(): void {
  const label = useValue("label");
  label.set("Lead");
  // @ts-expect-error a label is text
  label.set(7);
  // @ts-expect-error a value that the processor writes, which the page can't set
  useValue("level").set([0, 0]);
  // @ts-expect-error a value that the plugin's `GainValues` doesn't have
  useValue("name");
  // @ts-expect-error a command that the plugin doesn't have
  useCommand("learn_gain");
  // @ts-expect-error a parameter that the plugin doesn't declare
  useParam("volume");
}
