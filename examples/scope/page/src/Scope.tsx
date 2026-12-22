// The scope's page: the trace that the plugin's processor writes, drawn as a
// line from the oldest point on the left to the newest on the right.

import { useValue } from "./generated/hapto";

/** Returns the points of the line for `trace`, in a drawing one unit wide for
    each point and two units high, where full scale is at the top and its
    negative at the bottom. A point past full scale is drawn at the edge. */
export function points(trace: readonly number[]): string {
  return trace.map((sample, index) => `${index},${1 - Math.max(-1, Math.min(1, sample))}`).join(" ");
}

export function Scope() {
  const trace = useValue("trace").value ?? [];
  const width = Math.max(trace.length - 1, 1);
  return (
    <main>
      <h1>Scope</h1>
      <svg role="img" aria-label="The last samples that played" viewBox={`0 0 ${width} 2`} preserveAspectRatio="none">
        <line className="axis" x1={0} y1={1} x2={width} y2={1} />
        <polyline className="trace" points={points(trace)} />
      </svg>
    </main>
  );
}
