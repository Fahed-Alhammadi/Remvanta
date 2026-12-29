import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FileLine } from "./fileline";
import type { Way } from "./fileline";

const way = () => { const sent: unknown[] = []; return { sent, bufferedAmount: 5, most: 100, send: (d: unknown) => { sent.push(d); } } satisfies Way & { sent: unknown[] }; };
let answers: { now?: Way; late?: Way };
let cuts: number;
let line: FileLine;
beforeEach(() => { vi.useFakeTimers(); answers = {}; cuts = 0; line = new FileLine((waited) => (waited ? answers.late : answers.now), () => { cuts++; }); });
afterEach(() => { vi.useRealTimers(); });

it("takes the way that is there at the first message, and keeps it", () => {
  const [first, second] = [way(), way()];
  answers.now = first;
  line.send("a");
  answers.now = second;
  line.look();
  line.send("b");
  expect([first.sent, second.sent]).toEqual([["a", "b"], []]);
  expect([line.bufferedAmount, line.most]).toEqual([5, 100]);
  expect([line.uses(first), line.uses(second)]).toEqual([true, false]);
});

it("waits for WebRTC, but not longer than 5 seconds", () => {
  const [rtc, tunnel] = [way(), way()];
  answers.late = tunnel;
  line.send("a");
  vi.advanceTimersByTime(4000);
  answers.now = rtc;
  line.look();
  expect(rtc.sent).toEqual(["a"]);

  line.gone(rtc);
  answers.now = undefined;
  line.send("b");
  vi.advanceTimersByTime(4900);
  expect(tunnel.sent).toEqual([]);
  vi.advanceTimersByTime(100);
  expect(tunnel.sent).toEqual(["b"]);
});

it("a cut ends what is on the way, and the next message chooses again", () => {
  const [first, second, other] = [way(), way(), way()];
  answers.now = first;
  line.send("a");
  line.gone(other);
  expect(cuts).toBe(0);
  line.gone(first);
  expect(cuts).toBe(1);
  answers.now = second;
  // The rest of a file that was cut goes nowhere.
  line.send(new ArrayBuffer(1));
  line.send("b");
  expect(second.sent).toEqual(["b"]);
});

it("gives up when there is no way at all", () => {
  line.send("a");
  vi.advanceTimersByTime(5000);
  expect(cuts).toBe(1);
  const late = way();
  answers.now = late;
  line.look();
  expect(late.sent).toEqual([]);
});
