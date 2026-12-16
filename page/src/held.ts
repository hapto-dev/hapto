// What the page client holds before the native side answers its `ready`.
//
// A held call is a barrier: a write made before it goes out before it, and a
// write made after it goes out after it. That is the order of sending. The
// plugin runs a call at its next tick, so a write that goes out after a call
// and before that tick takes effect before it. A held step, reset or enter is
// a barrier too, because the native side works out its value from the value
// before it. So is a request about a parameter's MIDI learn or its menu, or
// about a remap, because the native side must apply the writes made before it
// first.
// Between two barriers each parameter has a run of pieces, in the order they
// were made:
//
// - a set, whose value the parameter's later sets replace until a begin or an
//   end;
// - a gesture begun and ended there: its begins, its latest set, its ends;
// - a gesture begun there and still open, which every later write to the
//   parameter between the same barriers joins;
// - ends with no open gesture of the run to join: they close gestures begun
//   before the barrier, or nothing, and go out as the page made them.
//
// Between two barriers the pieces of every parameter go out in the order they
// were started. A write that joins its parameter's newest piece goes out where
// that piece does, possibly before another parameter's earlier write.
//
// A set and an ended gesture are whole: dropping one leaves every other gesture
// open or closed as it was. Only whole pieces are ever dropped, and never the
// newest piece carrying a value between two barriers. So what goes out opens
// and closes each parameter's gestures as the page did, and at each barrier
// every parameter stands at the gesture depth and the value the page had given
// it when it made the barrier.
//
// A value the plugin binds has no gestures: between two barriers each value's
// key holds one write, the latest the page made, which goes out where the
// key's first write there was started. So at each barrier every value stands
// at what the page had written to it when it made the barrier. A value's key
// is its own: it never meets a parameter's, even one of the same name.

import type { PageMessage } from "./generated/protocol";

/** A write to one parameter. */
export type ParamWrite = Extract<PageMessage, { type: "gestureBegin" | "set" | "gestureEnd" }>;
/** A write to one value the plugin binds. */
export type ValueWrite = Extract<PageMessage, { type: "setValue" }>;
/** A write whose value the native side computes from the parameter's own
    step, default or units. */
export type ComputedWrite = Extract<PageMessage, { type: "step" | "reset" | "enter" }>;

/** A request about a parameter's MIDI learn or its menu. */
export type LearnMenuWrite = Extract<PageMessage, { type: (typeof LEARN_MENU)[number] }>;
/** A request about a remap. */
export type RemapWrite = Extract<PageMessage, { type: (typeof REMAP)[number] }>;
/** A write that waits as a barrier. */
type BarrierWrite = ComputedWrite | LearnMenuWrite | RemapWrite;

/** The types of the requests about learn and menus. */
const LEARN_MENU = ["learn", "forget", "cancelLearn", "menu", "listMenu", "choose"] as const;
/** The types of the requests about remaps. */
const REMAP = ["learnRemap", "forgetRemap", "cancelLearnRemap", "reverseRemap"] as const;
/** The types of the writes that wait as barriers. */
const BARRIERS: ReadonlySet<string> = new Set(["step", "reset", "enter", ...LEARN_MENU, ...REMAP]);

/** Whether `write` waits as a barrier: a computed one, or a request about
    learn, a menu or a remap. */
const isBarrier = (write: ParamWrite | ValueWrite | BarrierWrite): write is BarrierWrite =>
  BARRIERS.has(write.type);
/** A call that the native side answers with a reply: a native command, or
    a request about a preset. */
export type CallMessage = Extract<
  PageMessage,
  { type: "invoke" | "loadPreset" | "savePreset" | "renamePreset" | "deletePreset" }
>;

/** The most whole pieces one parameter keeps: sets, and gestures begun and
    ended between the same two barriers. The barriers cut what waits into
    intervals. Past the cap the oldest whole piece goes, except in each interval
    the newest piece carrying a value: it holds what the parameter stood at when
    that interval's barrier was made. No other piece is ever dropped. So a
    parameter with pieces in `r` intervals keeps at most
    `max(HELD_PER_PARAM, r)` whole pieces, and `r` is at most
    `HELD_BARRIERS + 1`. In each interval it has at most one open gesture and
    one piece of ends more than its whole pieces there, so at most
    `2 * max(HELD_PER_PARAM, r) + 2 * r` pieces in all. A piece is a few
    numbers. A gesture or a piece of ends goes out as one message per begin and
    end the page made. A value's key keeps one write per interval it was
    written in, so at most `HELD_BARRIERS + 1`. */
export const HELD_PER_PARAM = 16;
/** The most barriers that wait: calls, steps, resets, enters and requests
    about learn, menus and remaps. Past it the next call is refused, and the next
    of the others is dropped. */
export const HELD_BARRIERS = 256;

/** A set, whose value the parameter's later sets replace until a begin or an
    end. */
type SetPiece = { kind: "set"; value: number };
/** A gesture begun and ended between two barriers: `begins` begins, the
    latest set, then as many ends. */
type GesturePiece = { kind: "gesture"; begins: number; value: number | undefined };
/** A gesture begun and still open: fewer ends than begins so far. */
type OpenPiece = { kind: "open"; begins: number; ends: number; value: number | undefined };
/** Ends with no open gesture of the run to join. */
type EndsPiece = { kind: "ends"; count: number };
/** `started` orders the pieces of different parameters. */
type Piece = { started: number } & (SetPiece | GesturePiece | OpenPiece | EndsPiece);

const isWhole = (piece: Piece): boolean => piece.kind === "set" || piece.kind === "gesture";

const carriesValue = (piece: Piece): boolean =>
  piece.kind === "set" || ((piece.kind === "gesture" || piece.kind === "open") && piece.value !== undefined);

const startOf = (run: Piece[]): number => run[0]?.started ?? Infinity;

/** A value's latest write between two barriers, ordered by its key's first
    write there. */
type HeldValue = { value: unknown; started: number };

/** The writes between two barriers, and the barrier that ends them. */
interface Interval {
  /** Each parameter's pieces, oldest first; never an empty one. */
  runs: Map<string, Piece[]>;
  /** Each value's write, by key. */
  values: Map<string, HeldValue>;
  /** Undefined for the newest interval, which takes the writes. */
  barrier: CallMessage | BarrierWrite | undefined;
}

/** Adds `write` to its parameter's run, a new piece taking `started`. Returns
    whether it made a new whole piece. */
function hold(run: Piece[], write: ParamWrite, started: number): boolean {
  const last = run.at(-1);
  if (last?.kind === "open") {
    if (write.type === "set") last.value = write.normalized;
    else if (write.type === "gestureBegin") last.begins += 1;
    else if (++last.ends === last.begins) {
      run[run.length - 1] = { kind: "gesture", begins: last.begins, value: last.value, started: last.started };
      return true;
    }
    return false;
  }
  switch (write.type) {
    case "set":
      if (last?.kind === "set") {
        last.value = write.normalized;
        return false;
      }
      run.push({ kind: "set", value: write.normalized, started });
      return true;
    case "gestureBegin":
      run.push({ kind: "open", begins: 1, ends: 0, value: undefined, started });
      return false;
    case "gestureEnd":
      if (last?.kind === "ends") last.count += 1;
      else run.push({ kind: "ends", count: 1, started });
      return false;
  }
}

/** A piece being handed out: its begins, then its set if it has one, then its
    ends. `sent` counts what went. Counted rather than listed, since one piece
    can stand for many thousands of begins or ends. */
interface Taking {
  param: string;
  begins: number;
  value: number | undefined;
  ends: number;
  sent: number;
}

function taking(param: string, piece: Piece): Taking {
  const of = (begins: number, value: number | undefined, ends: number): Taking => ({
    param,
    begins,
    value,
    ends,
    sent: 0,
  });
  switch (piece.kind) {
    case "set":
      return of(0, piece.value, 0);
    case "ends":
      return of(0, undefined, piece.count);
    case "gesture":
      return of(piece.begins, piece.value, piece.begins);
    case "open":
      return of(piece.begins, piece.value, piece.ends);
  }
}

/** The next message of the piece being handed out, or undefined once all went. */
function nextOf(out: Taking): ParamWrite | undefined {
  const index = out.sent++;
  const { param, begins, value, ends } = out;
  if (index < begins) return { type: "gestureBegin", param };
  const after = index - begins - (value === undefined ? 0 : 1);
  if (after < 0 && value !== undefined) return { type: "set", param, normalized: value };
  return after < ends ? { type: "gestureEnd", param } : undefined;
}

/** How much one parameter holds, to check the bound `HELD_PER_PARAM` states. */
export interface Census {
  whole: number;
  pieces: number;
  /** The intervals between barriers it has pieces in. */
  runs: number;
}

/** Writes and calls held in order, bounded as `HELD_PER_PARAM` states. */
export interface HeldQueue {
  /** Holds a write. Past the cap it drops a whole piece, as `HELD_PER_PARAM`
      states; a value's write replaces the key's held one until a barrier
      comes between. A step, reset, enter or request about learn, a menu or
      a remap is a barrier, which is dropped when `HELD_BARRIERS` barriers wait
      already. Returns false when it dropped the write. */
  write(write: ParamWrite | ValueWrite | BarrierWrite): boolean;
  /** Holds a call, a barrier after every write held so far. Holds nothing
      and returns false when `HELD_BARRIERS` barriers wait already. */
  call(message: CallMessage): boolean;
  /** Takes the oldest held message, or undefined when nothing is held. A write
      held while a piece's messages are being taken goes after them. */
  take(): PageMessage | undefined;
  clear(): void;
}

const censuses = new WeakMap<HeldQueue, { param(param: string): Census; value(key: string): number }>();

/** How much `queue` holds for `param`: for tests, which check the bound. */
export function census(queue: HeldQueue, param: string): Census {
  return censuses.get(queue)?.param(param) ?? { whole: 0, pieces: 0, runs: 0 };
}

/** How many writes `queue` holds for the value `key`: for tests, which check
    the bound. */
export function valueCensus(queue: HeldQueue, key: string): number {
  return censuses.get(queue)?.value(key) ?? 0;
}

export function heldQueue(): HeldQueue {
  const fresh = (): Interval => ({ runs: new Map(), values: new Map(), barrier: undefined });
  let intervals: Interval[] = [fresh()];
  // The piece `take` is handing out.
  let out: Taking | undefined;
  let started = 0;

  function runsOf(param: string): { interval: Interval; run: Piece[] }[] {
    return intervals.flatMap((interval) => {
      const run = interval.runs.get(param);
      return run ? [{ interval, run }] : [];
    });
  }

  // Each write adds at most one whole piece, so dropping one restores the cap,
  // unless every whole piece is some interval's value.
  function trim(param: string): void {
    const runs = runsOf(param);
    if (runs.flatMap(({ run }) => run).filter(isWhole).length <= HELD_PER_PARAM) return;
    // What the parameter stood at when each interval's call was made.
    const kept = new Set<Piece>();
    for (const { run } of runs) {
      const newest = run.reduce<Piece | undefined>((found, piece) => (carriesValue(piece) ? piece : found), undefined);
      if (newest) kept.add(newest);
    }
    for (const { interval, run } of runs) {
      const index = run.findIndex((piece) => isWhole(piece) && !kept.has(piece));
      if (index < 0) continue;
      run.splice(index, 1);
      // Two pieces of ends the dropped piece kept apart become one, so a run
      // never holds more pieces of ends than whole pieces, plus one.
      const before = run[index - 1];
      const after = run[index];
      if (before?.kind === "ends" && after?.kind === "ends") {
        before.count += after.count;
        run.splice(index, 1);
      }
      if (run.length === 0) interval.runs.delete(param);
      return;
    }
  }

  // Ends the newest interval with `message`, unless `HELD_BARRIERS` wait.
  function barrier(message: CallMessage | BarrierWrite): boolean {
    if (intervals.length - 1 >= HELD_BARRIERS) return false;
    intervals[intervals.length - 1]!.barrier = message;
    intervals.push(fresh());
    return true;
  }

  const queue: HeldQueue = {
    write(write) {
      if (isBarrier(write)) return barrier(write);
      const { runs, values } = intervals[intervals.length - 1]!;
      if (write.type === "setValue") {
        const held = values.get(write.key);
        if (held) held.value = write.value;
        else values.set(write.key, { value: write.value, started: started++ });
        return true;
      }
      let run = runs.get(write.param);
      if (!run) runs.set(write.param, (run = []));
      if (hold(run, write, started++)) trim(write.param);
      return true;
    },
    call: barrier,
    take() {
      for (;;) {
        const message = out && nextOf(out);
        if (message) return message;
        out = undefined;
        const oldest = intervals[0]!;
        // The parameter whose next piece started first.
        let next: [string, Piece[]] | undefined;
        for (const entry of oldest.runs) {
          if (!next || startOf(entry[1]) < startOf(next[1])) next = entry;
        }
        // The value whose write started first, when it started before that.
        let value: [string, HeldValue] | undefined;
        for (const entry of oldest.values) {
          if (!value || entry[1].started < value[1].started) value = entry;
        }
        if (value && value[1].started < (next ? startOf(next[1]) : Infinity)) {
          const [key, held] = value;
          oldest.values.delete(key);
          return { type: "setValue", key, value: held.value };
        }
        if (next) {
          const [param, run] = next;
          const piece = run.shift();
          if (run.length === 0) oldest.runs.delete(param);
          if (piece) out = taking(param, piece);
          continue;
        }
        if (!oldest.barrier) return undefined;
        intervals.shift();
        return oldest.barrier;
      }
    },
    clear() {
      intervals = [fresh()];
      out = undefined;
    },
  };
  censuses.set(queue, {
    param(param) {
      const runs = runsOf(param);
      const pieces = runs.flatMap(({ run }) => run);
      return { whole: pieces.filter(isWhole).length, pieces: pieces.length, runs: runs.length };
    },
    value: (key) => intervals.filter((interval) => interval.values.has(key)).length,
  });
  return queue;
}
