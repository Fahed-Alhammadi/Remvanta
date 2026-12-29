import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Picture, canDecode, streamOf } from "./picture";
import type { Bytes } from "./protocol";

/** Stands in for the browser's decoder: the test says when a picture comes out, and when it breaks. */
class FakeDecoder {
  static all: FakeDecoder[] = [];
  static supported = true;
  static isConfigSupported = async (config: object) => ({ supported: FakeDecoder.supported, config });
  state = "unconfigured";
  configs: { codec: string; hardwareAcceleration?: string }[] = [];
  chunks: { type: string; timestamp: number }[] = [];
  constructor(private readonly init: { output(frame: object): void; error(e: Error): void }) { FakeDecoder.all.push(this); }
  configure(config: { codec: string }) { this.state = "configured"; this.configs.push(config); }
  decode(chunk: { type: string; timestamp: number }) { if (this.state !== "configured") throw new Error("not configured"); this.chunks.push(chunk); }
  close() { this.state = "closed"; }
  give(timestamp: number, displayWidth = 1920, displayHeight = 1080) { this.init.output({ timestamp, displayWidth, displayHeight, close: () => { open--; } }); open++; }
  fail() { this.state = "closed"; this.init.error(new Error("broken")); }
}
/** Frames that nobody closed. The browser has only a few. */
let open = 0;
let said: object[];
let drawn: number;
let canvas: { width: number; height: number };
let page: { visibilityState: string; addEventListener(t: string, f: () => void): void; removeEventListener(t: string, f: () => void): void };
let listeners: Set<() => void>;
let picture: Picture;
const decoder = () => FakeDecoder.all.at(-1)!;
const look = (state: "hidden" | "visible") => { page.visibilityState = state; for (const f of [...listeners]) f(); };

const SPS = [0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x28, 1, 2];
const SMALL = [0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 1, 2];
const REST = [0, 0, 0, 1, 0x65, 9, 9];
function piece(n: number, data: number[], whole: boolean, last = true): Bytes {
  const out = new Uint8Array(5 + data.length);
  out[0] = (last ? 1 : 0) | (whole ? 2 : 0);
  new DataView(out.buffer).setUint32(1, n);
  out.set(data, 5);
  return out;
}
const whole = (n: number, sps = SPS) => piece(n, [...sps, ...REST], true);
const change = (n: number) => piece(n, [0, 0, 0, 1, 0x41, 7], false);

beforeEach(() => {
  FakeDecoder.all = []; FakeDecoder.supported = true; open = 0; said = []; drawn = 0; listeners = new Set();
  canvas = { width: 300, height: 150 };
  Object.assign(canvas, { getContext: () => ({ drawImage: () => { drawn++; } }) });
  page = { visibilityState: "visible", addEventListener: (_, f) => { listeners.add(f); }, removeEventListener: (_, f) => { listeners.delete(f); } };
  vi.useFakeTimers();
  vi.stubGlobal("document", page);
  vi.stubGlobal("VideoDecoder", FakeDecoder);
  vi.stubGlobal("EncodedVideoChunk", class { constructor(init: object) { Object.assign(this, init); } });
  picture = new Picture(() => canvas as unknown as HTMLCanvasElement, (m) => said.push(m), () => {});
  picture.begin();
  picture.follow(true);
});
afterEach(() => { picture.close(); vi.useRealTimers(); vi.unstubAllGlobals(); });

it("shows a picture that came in pieces, and says so only once it is shown", () => {
  const data = [...SPS, ...REST];
  picture.piece(piece(1, data.slice(0, 6), true, false));
  picture.piece(piece(1, data.slice(6), true));
  expect(decoder().configs).toMatchObject([{ codec: "avc1.42c028", optimizeForLatency: true }]);
  expect(decoder().chunks).toMatchObject([{ type: "key", timestamp: 1, data: new Uint8Array(data) }]);
  expect(said).toEqual([]);
  decoder().give(1);
  expect(said).toEqual([{ t: "ack", n: 1 }]);
  expect([drawn, open, canvas.width, canvas.height]).toEqual([1, 0, 1920, 1080]);
  picture.piece(change(2));
  decoder().give(2);
  expect(said.at(-1)).toEqual({ t: "ack", n: 2 });
});

it("follows a change of size at a whole picture", () => {
  picture.piece(whole(1));
  decoder().give(1);
  picture.piece(whole(2, SMALL));
  expect(decoder().configs.map((c) => c.codec)).toEqual(["avc1.42c028", "avc1.42c01f"]);
  decoder().give(2, 1280, 720);
  expect([canvas.width, canvas.height]).toEqual([1280, 720]);
  // The same description again is no reason to set the decoder up again.
  picture.piece(whole(3, SMALL));
  expect(decoder().configs).toHaveLength(2);
});

it("a decoder error asks once for a whole picture, and throws the others away until it comes", () => {
  picture.piece(whole(1));
  decoder().give(1);
  picture.piece(change(2));
  decoder().fail();
  expect(said.slice(1)).toEqual([{ t: "key", n: 2 }]);
  for (const n of [3, 4]) picture.piece(change(n));
  vi.advanceTimersByTime(1500);
  expect(said.slice(1)).toEqual([{ t: "key", n: 2 }]);
  picture.piece(whole(5));
  expect(FakeDecoder.all).toHaveLength(2);
  expect(decoder().chunks.map((c) => c.timestamp)).toEqual([5]);
  decoder().give(5);
  expect(said.at(-1)).toEqual({ t: "ack", n: 5 });
});

it("a decoder that breaks on every whole picture is not fed as fast as the line can", () => {
  picture.piece(whole(1));
  decoder().fail();
  expect(said).toEqual([{ t: "key", n: 1 }]);
  picture.piece(whole(2));
  // The second try leaves the graphics card out.
  expect(decoder().configs[0]!.hardwareAcceleration).toBe("prefer-software");
  decoder().fail();
  expect(said).toHaveLength(1);
  vi.advanceTimersByTime(1000);
  expect(said).toEqual([{ t: "key", n: 1 }, { t: "key", n: 2 }]);
});

it("does not ask again when a whole picture came by itself meanwhile", () => {
  picture.piece(whole(1));
  decoder().fail();
  picture.piece(whole(2));
  decoder().fail();
  vi.advanceTimersByTime(500);
  picture.piece(whole(3));
  decoder().give(3);
  vi.advanceTimersByTime(5000);
  expect(said).toEqual([{ t: "key", n: 1 }, { t: "ack", n: 3 }]);
});

it("in the background it neither decodes nor answers, and asks for a whole picture when it is back", () => {
  picture.piece(whole(1));
  look("hidden");
  // What was in the decoder is not shown any more.
  decoder().give(1);
  picture.piece(change(2));
  picture.piece(whole(3));
  expect(said).toEqual([]);
  expect([drawn, open]).toEqual([0, 0]);
  look("visible");
  expect(said).toEqual([{ t: "key", n: 3 }]);
  picture.piece(change(4));
  picture.piece(whole(5));
  expect(decoder().chunks.map((c) => c.timestamp)).toEqual([5]);
});

it("shows nothing that comes while the picture takes the other path", () => {
  picture.piece(whole(1));
  picture.follow(false);
  decoder().give(1);
  picture.piece(change(2));
  look("hidden");
  look("visible");
  expect(said).toEqual([]);
  picture.follow(true);
  picture.piece(change(3));
  picture.piece(whole(4));
  decoder().give(4);
  expect(said).toEqual([{ t: "ack", n: 4 }]);
});

it("starts from nothing with a new tunnel", () => {
  picture.piece(whole(1));
  picture.piece(piece(2, [1], false, false));
  const before = decoder();
  picture.begin();
  before.give(1);
  expect([drawn, open, said.length]).toEqual([0, 0, 0]);
  picture.piece(whole(1));
  decoder().give(1);
  expect(said).toEqual([{ t: "ack", n: 1 }]);
});

it.each([
  ["a number that is not the next", () => whole(3)],
  ["no head", () => new Uint8Array(4)],
  ["a piece with nothing in it that is not the last", () => piece(1, [], true, false)],
  ["a number in the middle of another picture", () => { picture.piece(piece(1, [1], true, false)); return piece(2, [1], true); }],
])("refuses %s", (_, make) => {
  const wrong = make();
  expect(() => picture.piece(wrong)).toThrow();
});

it("leaves nothing on the page when it is over", () => {
  picture.piece(whole(1));
  decoder().give(1);
  picture.close();
  expect([canvas.width, canvas.height]).toEqual([0, 0]);
  expect(decoder().state).toBe("closed");
  expect(listeners.size).toBe(0);
});

it("knows whether this browser can decode it", async () => {
  expect(await canDecode()).toBe(true);
  FakeDecoder.supported = false;
  expect(await canDecode()).toBe(false);
  vi.stubGlobal("VideoDecoder", undefined);
  expect(await canDecode()).toBe(false);
});

it("reads the stream's own description", () => {
  expect(streamOf(new Uint8Array([0, 0, 1, 0x67, 0x64, 0, 0x33, 5, 0, 0, 1, 0x68]))).toEqual({ codec: "avc1.640033", description: "67640033" + "05" });
  expect(streamOf(new Uint8Array(REST))).toBeUndefined();
});

it("asks again when pictures arrive and none is shown, and more and more rarely", () => {
  const keys = () => said.filter((m) => (m as { t: string }).t === "key");
  // No canvas on the page: nothing can be drawn, and no word goes back.
  Object.assign(canvas, { getContext: () => null });
  picture.piece(whole(1));
  decoder().give(1);
  picture.piece(change(2));
  decoder().give(2);
  vi.advanceTimersByTime(1900);
  expect(said).toEqual([]);
  vi.advanceTimersByTime(200);
  expect(said).toEqual([{ t: "key", n: 2 }]);
  vi.advanceTimersByTime(3800);
  expect(keys()).toHaveLength(1);
  vi.advanceTimersByTime(300);
  expect(keys()).toHaveLength(2);
  vi.advanceTimersByTime(7000);
  expect(keys()).toHaveLength(2);
  // The decoder gave everything back: it is not the one that is stuck.
  expect(FakeDecoder.all).toHaveLength(1);
  // Shown again: it is quiet.
  Object.assign(canvas, { getContext: () => ({ drawImage: () => { drawn++; } }) });
  picture.piece(whole(3));
  decoder().give(3);
  vi.advanceTimersByTime(60_000);
  expect(said.slice(2)).toEqual([{ t: "ack", n: 3 }]);
  // After a picture that was shown in time it asks as soon as at first.
  picture.piece(change(4));
  vi.advanceTimersByTime(2100);
  expect(keys()).toHaveLength(3);
});

it("replaces a decoder that takes everything and gives nothing, and does not ask for whole pictures without an end", () => {
  let n = 1;
  picture.piece(whole(n));
  let answered = 0;
  for (let ms = 0; ms < 600_000; ms += 100) {
    vi.advanceTimersByTime(100);
    // The computer answers each time with a whole picture.
    for (; answered < said.length; answered++) picture.piece(whole(++n));
  }
  expect(said.every((m) => (m as { t: string }).t === "key")).toBe(true);
  expect(said.length).toBeLessThanOrEqual(22);
  expect(FakeDecoder.all.length).toBeGreaterThan(5);
  // Every second one does without the graphics card.
  expect(FakeDecoder.all.slice(0, 4).map((d) => d.configs[0]!.hardwareAcceleration)).toEqual([undefined, "prefer-software", undefined, "prefer-software"]);
  expect(FakeDecoder.all.slice(0, -1).every((d) => d.state === "closed")).toBe(true);
  // One that works shows it.
  decoder().give(n);
  expect(said.at(-1)).toEqual({ t: "ack", n });
});

it("asks when an older picture came out and the newest did not", () => {
  picture.piece(whole(1));
  picture.piece(change(2));
  decoder().give(1);
  expect(said).toEqual([{ t: "ack", n: 1 }]);
  vi.advanceTimersByTime(2100);
  expect(said).toEqual([{ t: "ack", n: 1 }, { t: "key", n: 2 }]);
});

it("asks for a picture that the decoder holds back, but not in the background or on the other path", () => {
  picture.piece(whole(1));
  decoder().give(1);
  picture.piece(change(2));
  vi.advanceTimersByTime(2100);
  expect(said).toEqual([{ t: "ack", n: 1 }, { t: "key", n: 2 }]);
  look("hidden");
  vi.advanceTimersByTime(10_000);
  expect(said).toHaveLength(2);
  look("visible");
  expect(said).toHaveLength(3);
  picture.piece(whole(3));
  picture.follow(false);
  vi.advanceTimersByTime(10_000);
  expect(said).toHaveLength(3);
});

it("does not ask a slow computer's page for whole pictures without an end", () => {
  // Each picture is shown three seconds after it came.
  let n = 0;
  for (let second = 0; second < 600; second += 3) {
    picture.piece(n ? change(n + 1) : whole(1));
    n++;
    vi.advanceTimersByTime(3000);
    decoder().give(n);
  }
  expect(said.filter((m) => (m as { t: string }).t === "key").length).toBeLessThanOrEqual(2);
});
