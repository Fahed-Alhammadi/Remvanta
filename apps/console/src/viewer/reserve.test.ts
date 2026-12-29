import { expect, it } from "vitest";
import { measure } from "./listen";
import { PACKET, RATE, Reserve } from "./reserve";

const MS = RATE / 1000;
/** The computer's sound: a tone of 440 Hz that began with packet 1. */
const tone = (frame: number) => 0.5 * Math.sin((2 * Math.PI * 440 * frame) / RATE);
const packet = (n: number) => { const one = Float32Array.from({ length: PACKET }, (_, i) => tone((n - 1) * PACKET + i)); return [one, one.slice()] as [Float32Array, Float32Array]; };

/**
 * Plays for some seconds. `comes` says when packet n is there, in ms, or that it never comes. Packet n
 * is made at (n - 1) * 20 ms. `still`: from when to when the browser's output stands still, in ms: packets
 * come, and nothing is played. Gives what was heard, and how late at each block.
 */
function play(seconds: number, comes: (n: number) => number | undefined, still = [0, 0]) {
  let now = 0;
  const reserve = new Reserve(() => now);
  const heard = new Float32Array(seconds * RATE);
  const coming: [number, number][] = [];
  for (let n = 1; n <= seconds * 50; n++) { const at = comes(n); if (at !== undefined) coming.push([at * MS, n]); }
  coming.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const late: (number | undefined)[] = [];
  for (let at = 0; at + 128 <= heard.length; at += 128) {
    now = Math.floor(at / MS);
    while (coming.length && coming[0]![0] <= at) { const [, n] = coming.shift()!; reserve.take(n, packet(n)); }
    if (at >= still[0]! * MS && at < still[1]! * MS) { late.push(undefined); continue; }
    const out = [heard.subarray(at, at + 128), new Float32Array(128)] as [Float32Array, Float32Array];
    reserve.fill(out);
    late.push(reserve.next === undefined ? undefined : (at + 128 - (reserve.next - PACKET)) / MS);
  }
  const lateAt = (second: number) => late[Math.floor((second * RATE) / 128)];
  return { heard, lateAt, part: (from: number, to: number) => heard.subarray(from * RATE, to * RATE) };
}
const quiet = (part: Float32Array) => part.filter((v) => Math.abs(v) < 1e-4).length / part.length;
/** The largest step from one sample to the next. The tone alone makes 0.029. */
const step = (part: Float32Array) => { let most = 0; for (let i = 1; i < part.length; i++) most = Math.max(most, Math.abs(part[i]! - part[i - 1]!)); return most; };

it("plays a tone as it was, a little later and without a gap", () => {
  const { part, lateAt } = play(5, (n) => n * 20 + 30);
  expect(measure(part(1, 5), RATE)).toBe(440);
  expect(quiet(part(1, 5))).toBeLessThan(0.01);
  expect(step(part(0, 5))).toBeLessThan(0.03);
  // 20 ms to fill a packet, 30 on the way, 60 in reserve, 3 for the block.
  expect(lateAt(3)).toBeGreaterThan(100);
  expect(lateAt(3)).toBeLessThan(115);
});

it("leaves out what comes more than 200 ms after its moment, and plays the rest at its place", () => {
  // Ten packets come 300 ms late, in the middle.
  const { part, lateAt } = play(4, (n) => n * 20 + (n > 100 && n <= 110 ? 330 : 30));
  expect(quiet(part(2.12, 2.24))).toBeGreaterThan(0.9);
  expect(lateAt(3.5)).toBeCloseTo(lateAt(1)!, 5);
  expect(measure(part(2.5, 4), RATE)).toBe(440);
  expect(step(part(0, 4))).toBeLessThan(0.05);
});

it("waits for what comes a little late, and comes back to the small reserve without a click", () => {
  // The line stands still for 200 ms: everything of that time comes at once.
  const { part, lateAt } = play(20, (n) => { const at = n * 20 + 30; return at > 2000 && at < 2200 ? 2200 : at; });
  expect(lateAt(1.5)).toBeLessThan(115);
  expect(lateAt(4)).toBeGreaterThan(200);
  expect(lateAt(4)).toBeLessThan(330);
  expect(lateAt(19)).toBeLessThan(140);
  expect(step(part(0, 20))).toBeLessThan(0.05);
  expect(measure(part(15, 20), RATE)).toBe(440);
});

it("does not play what piled up while the line stood still for longer", () => {
  const { lateAt, part } = play(8, (n) => { const at = n * 20 + 30; return at > 2000 && at < 3500 ? 3500 : at; });
  expect(lateAt(4)).toBeLessThan(330);
  expect(measure(part(4, 8), RATE)).toBe(440);
});

it.each([[2000, 2300], [2000, 2900], [2000, 3500], [30, 930], [30, 1530]])("comes back to the newest sound soon after the output stood still, from %i to %i ms", (from, to) => {
  const { part, lateAt } = play(8, (n) => n * 20 + 30, [from, to]);
  const again = to / 1000 + 1.2;
  expect(lateAt(again)).toBeLessThan(140);
  expect(lateAt(7.9)).toBeLessThan(140);
  expect(quiet(part(again, 8))).toBeLessThan(0.01);
  expect(measure(part(again, 8), RATE)).toBe(440);
  expect(step(part(0, from / 1000))).toBeLessThan(0.05);
  // The stop itself is a jump that nobody here can help.
  expect(step(part(to / 1000 + 0.01, 8))).toBeLessThan(0.05);
});

/** A line that stands still for 150 ms every four seconds: what was on the way then comes at once. */
const uneven = (n: number) => { const at = n * 20 + 30; return at % 4000 > 3000 && at % 4000 < 3150 ? Math.floor(at / 4000) * 4000 + 3150 : at; };

it("keeps the longer reserve of a line that stands still again and again", () => {
  const { part, lateAt } = play(24, uneven);
  // From the second time on nothing is missing, and it never went back to the small reserve.
  for (let second = 4; second < 24; second += 0.25) expect(lateAt(second)).toBeGreaterThan(190);
  expect(quiet(part(4, 24))).toBeLessThan(0.01);
  expect(step(part(4, 24))).toBeLessThan(0.03);
});

it("keeps that reserve also when the output stands still on such a line", () => {
  const { part, lateAt } = play(24, uneven, [9000, 9700]);
  expect(lateAt(9.8)).toBeGreaterThan(850);
  expect(Math.abs(lateAt(10.8)! - lateAt(8.5)!)).toBeLessThan(5);
  for (let second = 10; second < 24; second += 0.25) expect(lateAt(second)).toBeGreaterThan(190);
  expect(quiet(part(10.8, 24))).toBeLessThan(0.01);
});

/** The way is `long` ms longer until it is short for a few seconds, and then long again. */
it.each([[200, 3, 2], [250, 8, 1.5], [250, 8, 3], [180, 8, 3]])("keeps the reserve when a way that began %i ms longer is short after %i s, for %f s", (long, first, short) => {
  const { part, lateAt } = play(30, (n) => { const at = n * 20; return at + 30 + (at >= first * 1000 && at < (first + short) * 1000 ? 0 : long); });
  expect(lateAt(first + short - 0.1)).toBeCloseTo(lateAt(first - 0.1)!, 5);
  expect(quiet(part(1, 30))).toBeLessThan(0.003);
});

it.each([0.0001, -0.0001])("notices the stop also after 20 minutes in which the two clocks ran apart, by %f", (apart) => {
  let now = 0;
  const reserve = new Reserve(() => now);
  const some = packet(1);
  const out: [Float32Array, Float32Array] = [new Float32Array(480), new Float32Array(480)];
  const [end, stop] = [1_200_000, 700];
  const late: Record<number, number> = {};
  for (let [ms, n] = [0, 0]; ms <= end + 2000; ms += 10) {
    now = ms;
    while ((n + 1) * 20 * (1 + apart) <= ms) reserve.take(++n, some);
    if (ms <= end || ms > end + stop) reserve.fill(out);
    if (n) late[ms] = n * 20 - reserve.next! / MS;
  }
  expect(late[end + stop]).toBeGreaterThan(stop - 50);
  expect(late[end + 2000]).toBeLessThan(100);
});

it("goes along when the way has become longer for good", () => {
  const { lateAt, part } = play(8, (n) => n * 20 + (n > 100 ? 530 : 30));
  expect(quiet(part(2.2, 3.4))).toBeGreaterThan(0.9);
  expect(measure(part(4.5, 8), RATE)).toBe(440);
  expect(lateAt(6)).toBeGreaterThan(550);
});

it("knows a pause from a delay by the numbers", () => {
  const { lateAt, part } = play(6, (n) => (n > 100 && n <= 200 ? undefined : n * 20 + 30));
  expect(quiet(part(2.3, 4))).toBeGreaterThan(0.99);
  expect(lateAt(5)).toBeCloseTo(lateAt(1)!, 5);
  expect(quiet(part(4.2, 6))).toBeLessThan(0.01);
  expect(step(part(0, 6))).toBeLessThan(0.05);
});

it("keeps little, whatever numbers come", () => {
  const reserve = new Reserve(() => 0);
  for (let n = 1; n < 20_000; n++) reserve.take(n, packet(1));
  expect(reserve.waiting).toBeLessThanOrEqual(51);
  for (let i = 0; i < 500; i++) reserve.take(1e9 + i * 1e5, packet(1));
  expect(reserve.waiting).toBe(1);
});
