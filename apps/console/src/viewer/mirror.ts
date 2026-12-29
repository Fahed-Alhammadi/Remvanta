import { useEffect, useRef, useState } from "react";

// Whether the picture of a computer shows this very page: then it is the computer somebody sits at, and it shows itself
// in itself without end. A browser does not know which computer it runs on. So the page draws a few stripes for a moment
// (pages/control.tsx) and looks for them in the picture.

/** The widths of the stripes, 1 or 2, first a dark one, then a light one and so on. */
export type Stripes = number[];
const STRIPES = 29;
/** Light on both sides of them, as wide as so many. */
export const EDGE = 4;

export function stripes(): Stripes {
  return Array.from(crypto.getRandomValues(new Uint8Array(STRIPES)), (b) => 1 + (b & 1));
}

/** Whether the stripes are in the picture (RGBA). It can have been made smaller, and is never quite sharp. */
export function finds(want: Stripes, { data, width, height }: { data: Uint8ClampedArray; width: number; height: number }): boolean {
  const all = want.reduce((sum, w) => sum + w, 0);
  const lengths = new Uint16Array(width + 1);
  for (let y = 0; y < height; y += 2) {
    // How long it stays dark, then light, along this line. The first is a dark one, perhaps of no length.
    let n = 0;
    let dark = true;
    let from = 0;
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      const now = data[i]! * 3 + data[i + 1]! * 6 + data[i + 2]! < 1275;
      if (now === dark) continue;
      lengths[n++] = x - from;
      from = x;
      dark = now;
    }
    lengths[n++] = width - from;
    next: for (let first = 0; first + want.length <= n; first += 2) {
      let long = 0;
      for (let k = 0; k < want.length; k++) long += lengths[first + k]!;
      const one = long / all;
      if (one < 2) continue;
      for (let k = 0; k < want.length; k++) if (Math.abs(lengths[first + k]! - want[k]! * one) > one * 0.45) continue next;
      return true;
    }
  }
  return false;
}

// Once seen it is remembered in this browser, so that the page can say it before the next connection.
const key = "remvanta.this-computer";
export const thisComputer = {
  get(): string { try { return localStorage.getItem(key) ?? ""; } catch { return ""; } },
  set(id: string) { try { localStorage.setItem(key, id); } catch { /* Then it is seen again each time. */ } },
  forget() { try { localStorage.removeItem(key); } catch { /* Nothing was kept. */ } },
};

/** Looked for so often and so long. A computer's first pictures can take a few seconds on a slow line. */
const EVERY = 400;
const TIMES = 25;

/**
 * Looks for this page in the picture of computer `id`. Gives the stripes to draw meanwhile. They have to be found twice,
 * the second time new ones. `whole`: the computer has one screen only, so this page has to be in its picture. `picture`:
 * what shows it now.
 */
export function useMirror(id: string, shown: boolean, whole: boolean, picture: () => HTMLVideoElement | HTMLCanvasElement | null, found: () => void): Stripes | undefined {
  const [marks, setMarks] = useState<Stripes>();
  const now = useRef({ whole, picture, found });
  now.current = { whole, picture, found };
  useEffect(() => {
    if (!shown) return;
    let mine = stripes();
    let [left, seen] = [TIMES, 0];
    const done = () => { window.clearInterval(timer); setMarks(undefined); };
    const look = () => {
      // Out of sight, this page is in no picture.
      if (document.visibilityState === "hidden") return;
      const from = now.current.picture();
      const [width, height] = from instanceof HTMLVideoElement ? [from.videoWidth, from.videoHeight] : [from?.width ?? 0, from?.height ?? 0];
      if (!width || !height) return;
      const sheet = document.createElement("canvas");
      [sheet.width, sheet.height] = [width, height];
      const draw = sheet.getContext("2d", { willReadFrequently: true });
      if (from && draw) {
        draw.drawImage(from, 0, 0);
        if (finds(mine, draw.getImageData(0, 0, width, height))) {
          if (++seen === 2) { thisComputer.set(id); done(); return now.current.found(); }
          setMarks(mine = stripes());
          left = TIMES;
        }
      }
      if (--left > 0) return;
      // It was so once and is not any more.
      if (now.current.whole && thisComputer.get() === id) thisComputer.forget();
      done();
    };
    const timer = window.setInterval(look, EVERY);
    setMarks(mine);
    return done;
  }, [id, shown]);
  return marks;
}
