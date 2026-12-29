import { afterEach, beforeEach, expect, it, vi } from "vitest";

/** The worker as the page sees it. The test says when it speaks. */
class FakeWorker {
  static all: FakeWorker[] = [];
  asked: { id: number; ms: number }[] = [];
  onmessage?: (e: { data: number }) => void;
  onerror?: () => void;
  constructor() { FakeWorker.all.push(this); }
  silent = false;
  postMessage(m: { id: number; ms: number }) {
    if (m.id) this.asked.push(m);
    // No timer has the number 0: it is the question whether the worker still lives.
    else if (!this.silent) queueMicrotask(() => this.say(0));
  }
  ended = false;
  terminate() { this.ended = true; }
  say(data: number) { this.onmessage?.({ data }); }
}
let clock: typeof import("./clock");
beforeEach(async () => { vi.useFakeTimers(); vi.resetModules(); FakeWorker.all = []; clock = await import("./clock"); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

it("uses the page's timers where there is no worker, or none can be made", () => {
  for (const worker of [undefined, class { constructor() { throw new Error("SecurityError"); } }]) {
    vi.stubGlobal("Worker", worker);
    const [ticks, once] = [vi.fn(), vi.fn()];
    const stop = clock.every(100, ticks);
    clock.after(150, once);
    vi.advanceTimersByTime(400);
    stop();
    vi.advanceTimersByTime(400);
    expect([ticks.mock.calls.length, once.mock.calls.length]).toEqual([4, 1]);
  }
});

it("goes by the page until the worker speaks, then by the worker alone", async () => {
  vi.stubGlobal("Worker", FakeWorker);
  const [ticks, once] = [vi.fn(), vi.fn()];
  const stop = clock.every(100, ticks);
  clock.after(1000, once);
  const worker = FakeWorker.all[0]!;
  vi.advanceTimersByTime(200);
  expect([ticks.mock.calls.length, worker.asked]).toEqual([2, []]);
  worker.say(0);
  const [a, b] = worker.asked;
  expect([a!.ms, b!.ms]).toEqual([100, 1000]);
  await vi.advanceTimersByTimeAsync(10_000);
  expect([ticks.mock.calls.length, once.mock.calls.length]).toEqual([2, 0]);
  worker.say(a!.id);
  worker.say(b!.id);
  worker.say(b!.id);
  expect([ticks.mock.calls.length, once.mock.calls.length]).toEqual([3, 1]);
  stop();
  // It may have been on its way.
  worker.say(a!.id);
  expect(ticks).toHaveBeenCalledTimes(3);
  expect(worker.asked.slice(2)).toEqual([{ id: b!.id, ms: 0 }, { id: a!.id, ms: 0 }]);
  expect(FakeWorker.all).toHaveLength(1);
});

it("comes back to the page when the worker breaks, before or after it spoke", () => {
  vi.stubGlobal("Worker", FakeWorker);
  const ticks = vi.fn();
  clock.every(100, ticks);
  FakeWorker.all[0]!.say(0);
  FakeWorker.all[0]!.onerror?.();
  vi.advanceTimersByTime(300);
  expect(ticks).toHaveBeenCalledTimes(3);
  clock.every(100, ticks);
  expect(FakeWorker.all).toHaveLength(1);
  // A broken one may still live: it must not ring as well.
  expect(FakeWorker.all[0]!.ended).toBe(true);
});

it("takes over from a worker that says nothing any more, and only from such a one", async () => {
  vi.stubGlobal("Worker", FakeWorker);
  const ticks = vi.fn();
  const stop = clock.every(100, ticks);
  const worker = FakeWorker.all[0]!;
  worker.say(0);
  await vi.advanceTimersByTimeAsync(60_000);
  expect([worker.ended, ticks.mock.calls.length]).toEqual([false, 0]);
  worker.silent = true;
  await vi.advanceTimersByTimeAsync(12_000);
  expect(worker.ended).toBe(true);
  expect(ticks.mock.calls.length).toBeGreaterThan(10);
  // What it still had to say comes too late.
  const before = ticks.mock.calls.length;
  worker.say(1);
  expect(ticks).toHaveBeenCalledTimes(before);
  stop();
  vi.advanceTimersByTime(1000);
  expect(ticks).toHaveBeenCalledTimes(before);
});
