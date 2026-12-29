import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Bytes } from "./protocol";
import { Sound, canPlaySound } from "./sound";

/** Stands in for the browser's sound: the test says when it may be heard. */
class FakeContext {
  static last: FakeContext;
  static allowed = true;
  static broken = false;
  state = "suspended";
  onstatechange?: () => void;
  destination = {};
  asked = 0;
  modules: string[] = [];
  audioWorklet = { addModule: async (url: string) => { if (FakeContext.broken) throw new Error("no"); this.modules.push(url); } };
  constructor(readonly options: { sampleRate: number }) { FakeContext.last = this; if (FakeContext.allowed) queueMicrotask(() => this.to("running")); }
  to(state: string) { this.state = state; this.onstatechange?.(); }
  resume() { this.asked++; if (FakeContext.allowed) this.to("running"); return FakeContext.allowed ? Promise.resolve() : new Promise(() => {}); }
  async close() { this.to("closed"); }
}
let posted: { n: number; channels: Float32Array[] }[];
class FakeNode { port = { postMessage: (m: (typeof posted)[0]) => { posted.push(m); } }; connect() {} disconnect() {} }
class FakeDecoder {
  static all: FakeDecoder[] = [];
  static supported = true;
  static frames = 960;
  static isConfigSupported = async () => ({ supported: FakeDecoder.supported });
  state = "configured"; decodeQueueSize = 0; fails = false; at?: number;
  constructor(private readonly on: { output(d: object): void; error(e: Error): void }) { FakeDecoder.all.push(this); }
  configure() {}
  decode(c: { timestamp: number }) {
    if (this.fails) { this.state = "closed"; return this.on.error(new Error("broken")); }
    // As Chrome does it: the time goes on from the first packet, whatever the next ones say.
    this.at = this.at === undefined ? c.timestamp : this.at + 20_000;
    this.on.output({ timestamp: this.at, numberOfFrames: FakeDecoder.frames, numberOfChannels: 2, sampleRate: 48_000, copyTo() {}, close() { open--; } });
    open++;
  }
  close() { this.state = "closed"; }
}
let open = 0;
const listeners = new Map<string, () => void>();
const on = { hushed: vi.fn(), ready: vi.fn(), broken: vi.fn() };
const packet = (n: number, length = 100): Bytes => { const p = new Uint8Array(4 + length); new DataView(p.buffer).setUint32(0, n); return p; };
const settle = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };
const { decode } = FakeDecoder.prototype;

beforeEach(() => {
  FakeDecoder.prototype.decode = decode;
  posted = []; open = 0; listeners.clear(); FakeDecoder.all = []; FakeDecoder.supported = true; FakeDecoder.frames = 960; FakeContext.allowed = true; FakeContext.broken = false;
  for (const f of Object.values(on)) f.mockClear();
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", FakeContext);
  vi.stubGlobal("AudioWorkletNode", FakeNode);
  vi.stubGlobal("AudioDecoder", FakeDecoder);
  vi.stubGlobal("EncodedAudioChunk", class { constructor(init: object) { Object.assign(this, init); } });
  vi.stubGlobal("window", { addEventListener: (t: string, f: () => void) => listeners.set(t, f), removeEventListener: (t: string) => listeners.delete(t) });
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

it("says when it can play, and plays each packet at its number", async () => {
  const sound = new Sound(on);
  expect(on.ready).not.toHaveBeenCalled();
  sound.packet(packet(1)); // not ready yet: it is lost
  await settle();
  expect(on.ready).toHaveBeenCalledOnce();
  expect(FakeContext.last.options.sampleRate).toBe(48_000);
  expect(FakeContext.last.modules).toHaveLength(1);
  for (const n of [2, 3, 7]) sound.packet(packet(n));
  expect(posted.map((m) => m.n)).toEqual([2, 3, 7]);
  expect(open).toBe(0);
  sound.close();
  expect([FakeContext.last.state, FakeDecoder.all[0]!.state]).toEqual(["closed", "closed"]);
  sound.packet(packet(8));
  expect(posted).toHaveLength(3);
  vi.advanceTimersByTime(5000);
  expect(on.hushed.mock.calls.flat()).not.toContain(true);
});

it("throws at what no honest computer sends", async () => {
  const sound = new Sound(on);
  await settle();
  sound.packet(packet(5));
  for (const wrong of [packet(5), packet(4), packet(6, 0), packet(6, 1277), new Uint8Array(3)]) expect(() => sound.packet(wrong)).toThrow();
  sound.packet(packet(6, 1276));
  // An Opus packet can say that it holds more time than it should.
  FakeDecoder.frames = 5760;
  sound.packet(packet(7));
  expect([posted.map((m) => m.n), open]).toEqual([[5, 6], 0]);
});

it("does not feed a decoder that does not keep up", async () => {
  const sound = new Sound(on);
  await settle();
  sound.packet(packet(1));
  FakeDecoder.all[0]!.decodeQueueSize = 60;
  sound.packet(packet(2));
  expect(posted).toHaveLength(1);
});

it("waits for a click where the browser wants one, and plays nothing from before it", async () => {
  FakeContext.allowed = false;
  const sound = new Sound(on);
  await settle();
  // The computer is not asked to record what nobody hears.
  expect([on.ready.mock.calls.length, sound.ready]).toEqual([0, false]);
  vi.advanceTimersByTime(1000);
  expect(on.hushed).toHaveBeenLastCalledWith(true);
  sound.packet(packet(1));
  listeners.get("keydown")!(); // Escape is no sign of a person
  expect(on.hushed).toHaveBeenLastCalledWith(true);
  FakeContext.allowed = true;
  listeners.get("click")!();
  expect(on.hushed).toHaveBeenLastCalledWith(false);
  expect([on.ready.mock.calls.length, sound.ready]).toEqual([1, true]);
  FakeContext.last.to("suspended");
  FakeContext.last.to("running");
  expect(on.ready).toHaveBeenCalledOnce();
  expect(listeners.size).toBe(0);
  sound.packet(packet(2));
  expect(posted.map((m) => m.n)).toEqual([2]);
  sound.close();
});

it("says so when it does not start after a click either, as without any sound output", async () => {
  FakeContext.allowed = false;
  const person = { hasBeenActive: false };
  vi.stubGlobal("navigator", { userActivation: person });
  new Sound(on);
  await settle();
  listeners.get("keydown")?.();
  vi.advanceTimersByTime(60_000);
  // Nobody has clicked yet.
  expect([on.broken.mock.calls.length, on.hushed.mock.lastCall]).toEqual([0, [true]]);
  person.hasBeenActive = true;
  listeners.get("click")!();
  vi.advanceTimersByTime(4000);
  expect(on.broken).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1500);
  expect(on.broken).toHaveBeenCalledOnce();

  // It starts late, and one that was closed says nothing more.
  for (const then of [() => FakeContext.last.to("running"), (sound: Sound) => sound.close()]) {
    on.broken.mockClear();
    const sound = new Sound(on);
    await settle();
    vi.advanceTimersByTime(4000);
    then(sound);
    vi.advanceTimersByTime(60_000);
    expect(on.broken).not.toHaveBeenCalled();
  }
});

it("goes on after a broken packet, and gives up when every one breaks", async () => {
  const sound = new Sound(on);
  await settle();
  sound.packet(packet(1));
  FakeDecoder.all[0]!.fails = true;
  sound.packet(packet(2));
  sound.packet(packet(3));
  expect(posted.map((m) => m.n)).toEqual([1, 3]);
  expect(on.broken).not.toHaveBeenCalled();
  for (let n = 4; n < 40; n++) { FakeDecoder.all.at(-1)!.fails = true; sound.packet(packet(n)); }
  FakeDecoder.prototype.decode = vi.fn(function (this: FakeDecoder) { this.state = "closed"; (this as unknown as { on: { error(e: Error): void } }).on.error(new Error("broken")); });
  for (let n = 40; n < 60; n++) sound.packet(packet(n));
  expect(on.broken).toHaveBeenCalledOnce();
});

it("gives up when each packet decodes to something else than 20 ms, but not for one", async () => {
  const sound = new Sound(on);
  await settle();
  let n = 0;
  const some = (count: number, frames: number) => { FakeDecoder.frames = frames; for (let i = 0; i < count; i++) sound.packet(packet(++n)); };
  // The first piece of a decoder may be shorter. A new decoder would begin with a short one again.
  some(1, 648);
  some(1, 960);
  some(9, 1920);
  some(1, 960);
  expect(posted.map((m) => m.n)).toEqual([2, 12]);
  expect([on.broken.mock.calls.length, FakeDecoder.all.length]).toEqual([0, 1]);
  some(30, 1920);
  expect([on.broken.mock.calls.length, open]).toEqual([1, 0]);
});

it("says so when the player cannot be loaded, and knows whether this browser can decode", async () => {
  FakeContext.broken = true;
  new Sound(on);
  await settle();
  expect([on.broken.mock.calls.length, on.ready.mock.calls.length]).toEqual([1, 0]);
  expect(await canPlaySound()).toBe(true);
  FakeDecoder.supported = false;
  expect(await canPlaySound()).toBe(false);
  vi.stubGlobal("AudioDecoder", undefined);
  expect(await canPlaySound()).toBe(false);
});
