// A level as a meter shows it: up at once, and down gradually.

import { useLayoutEffect, useRef, useState } from "react";

/**
 * Returns `level` as a meter shows it. A higher level shows at once, and a
 * lower one is fallen to at `rate`, in the level's own units a second, one
 * step in each frame that the browser draws. Once it has arrived, it draws no
 * more.
 *
 * The plugin sends a value only when it changes, so nothing arrives while a
 * meter falls to a level that stays the same. This hook draws the fall itself.
 * A level that isn't finite shows at once, because nothing can fall to it.
 *
 * ```tsx
 * function Meter({ peak }: { peak: number }) {
 *   const decibels = useFalling(Math.max(-60, 20 * Math.log10(peak)), 24);
 *   return <meter min={-60} max={0} value={decibels} />;
 * }
 * ```
 */
export function useFalling(level: number, rate: number): number {
  const [shown, setShown] = useState(level);
  // What is shown, and when the fall's last frame was drawn. A fall goes on
  // from them when the level changes, as it may before every frame.
  const fall = useRef<{ shown: number; last: number | undefined }>({ shown: level, last: undefined });

  // Layout effect so that a higher level is on screen before the next paint.
  useLayoutEffect(() => {
    let frame = 0;
    const show = (value: number) => {
      fall.current.shown = value;
      setShown(value);
      if (value > level) frame = requestAnimationFrame(draw);
      else fall.current.last = undefined;
    };
    const draw = (now: number) => {
      const { shown: from, last = now } = fall.current;
      fall.current.last = now;
      show(Math.max(level, from - (rate * (now - last)) / 1000));
    };
    const from = fall.current.shown;
    const falls = from > level && Number.isFinite(from) && Number.isFinite(level);
    show(falls ? from : level);
    return () => cancelAnimationFrame(frame);
  }, [level, rate]);

  return shown;
}
