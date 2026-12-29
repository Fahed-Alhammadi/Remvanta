import { expect, it } from "vitest";
import { EDGE, finds, stripes } from "./mirror";
import type { Stripes } from "./mirror";

/** A picture of text-like marks, with the stripes at one place when there are any, `one` picture points each. */
function picture(marks: Stripes | undefined, one: number, blur = 0, width = 1280, height = 240) {
  const light = new Float32Array(width * height).fill(235);
  let seed = 7;
  const chance = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
  for (let y = 0; y < height; y++) {
    if (y % 14 > 9) continue;
    for (let x = 0; x < width;) { const w = 1 + Math.floor(chance() * 5); if (chance() < 0.5) light.fill(25, y * width + x, y * width + Math.min(width, x + w)); x += w; }
  }
  if (marks) {
    const all = marks.reduce((a, b) => a + b, 0) + 2 * EDGE;
    for (let y = 100; y < 100 + Math.round(8 * one / 5); y++) {
      for (let x = 0; x < all * one; x++) {
        let at = x / one - EDGE;
        let k = 0;
        while (at >= 0 && k < marks.length && at >= marks[k]!) at -= marks[k++]!;
        light[y * width + 333 + x] = at >= 0 && k < marks.length && k % 2 === 0 ? 16 : 250;
      }
    }
  }
  const data = new Uint8ClampedArray(width * height * 4).fill(255);
  for (let i = 0; i < light.length; i++) {
    let v = light[i]!;
    if (blur) v = v * (1 - 2 * blur) + ((light[i - 1] ?? v) + (light[i + 1] ?? v)) * blur;
    data.fill(v + (chance() - 0.5) * 30 * (blur ? 1 : 0), i * 4, i * 4 + 3);
  }
  return { data, width, height };
}

it.each([[5, 0], [10, 0.2], [3.75, 0.2], [2.5, 0.15]])("finds its stripes at %f points each, blurred by %f", (one, blur) => {
  for (let i = 0; i < 20; i++) { const mine = stripes(); expect(finds(mine, picture(mine, one, blur))).toBe(true); }
});

it("does not take other stripes or text for its own", () => {
  const [text, other] = [picture(undefined, 5), picture(stripes(), 5)];
  for (let i = 0; i < 300; i++) { const mine = stripes(); expect([finds(mine, text), finds(mine, other)]).toEqual([false, false]); }
});
