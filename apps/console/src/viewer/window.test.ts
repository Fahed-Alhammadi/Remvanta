import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { FilesWindow } from "./window";

interface Step { now: number; sent?: number; read?: number; at?: number; window: number; room?: Record<string, boolean> }
// The same examples as the core (Rust) is held to.
const { examples } = JSON.parse(readFileSync(new URL("../../../../contracts/vectors/files-window.json", import.meta.url), "utf8")) as { examples: { name: string; steps: Step[] }[] };

it.each(examples.map((e) => [e.name, e.steps] as const))("%s", (_, steps) => {
  const window = new FilesWindow();
  for (const step of steps) {
    if (step.sent !== undefined) window.sent(step.sent, step.now); else window.read(step.read!, step.at!, step.now);
    expect([step.now, window.size]).toEqual([step.now, step.window]);
    for (const [bytes, fits] of Object.entries(step.room ?? {})) expect([step.now, bytes, window.room(Number(bytes))]).toEqual([step.now, bytes, fits]);
  }
});

it("stays whole, whatever the computer says", () => {
  const window = new FilesWindow();
  for (const at of [Infinity, NaN, -1, 0.5, 2 ** 53, 2 ** 53 - 1, 0, 1]) {
    for (const bytes of [Infinity, NaN, -1, 0, 1, 1.5]) {
      window.sent(8192, 0);
      window.read(bytes, at, 0);
      window.read(8192, at, 50);
      expect(window.size).toBeGreaterThanOrEqual(16_384);
      expect(window.size).toBeLessThanOrEqual(4 * 2 ** 20);
      expect(Number.isInteger(window.size)).toBe(true);
    }
  }
});

/** What is on the line beside the file. */
interface On {
  kbps: number;
  /** There and back, in ms. */
  way: number;
  /** The word that was read waits up to so long behind pictures, a little longer each time for a second. */
  late?: number;
  /** From the 30th second on the way there is so much longer. */
  longer?: number;
  /** The computer takes no more than this. */
  diskKbps?: number;
  /** What goes before the endless file: so many files of so many bytes, two at once as the page sends them. */
  files?: [count: number, bytes: number][];
  /** A picture of so many bytes is on the line when the file begins. */
  picture?: number;
  /** From this ms on, the line carries only so many kbit/s. */
  falls?: [at: number, kbps: number];
}

/** Every frame of those files, and how much must have been read before it goes. */
function framesOf(files: [number, number][]): [bytes: number, once: number][] {
  const frames: [number, number][] = [];
  const ends = [0, 0];
  let sent = 0;
  for (const [count, bytes] of files) for (let n = 0; n < count; n++) {
    // Its offer, its bytes, and the word that it is complete.
    for (const frame of [90, ...Array<number>(Math.floor(bytes / 8192)).fill(8192), (bytes % 8192) + 9, 90]) {
      frames.push([frame, ends.at(-2)!]);
      sent += frame;
    }
    ends.push(sent);
  }
  return frames.reverse();
}

/**
 * A file on a line, with small messages first and with the frames as they are. What it adds to the time of a
 * mouse move behind it (on average, and at most for 95 of 100), in ms, and its share of what the line or the
 * disk can take, in percent. Both once it has settled. Behind a picture: from 5 to 15 s after the file began.
 */
function onALine({ kbps, way, late = 0, longer = 0, diskKbps = 0, files, picture = 0, falls }: On) {
  // One message of a file: 8 bytes, 32 KB, and a byte for each piece.
  const FRAMES = [8192, 8192, 8192, 8192, 13];
  const end = picture ? 15_000 : longer || files || falls ? 160_000 : 90_000;
  // With files before it, and when the line falls, everything counts from the first moment on.
  const settled = files || falls ? 0 : picture ? 5000 : end - 60_000;
  const window = new FilesWindow();
  type Event = { at: number; what: "mouse" | "arrives" | "read" | "tell" | "word"; bytes?: number; clock?: number };
  const events: Event[] = Array.from({ length: end / 50 }, (_, n) => ({ at: 50 * n + 7, what: "mouse" }));
  const put = (event: Event) => { let i = 0; let j = events.length; while (i < j) { const m = (i + j) >> 1; if (events[m]!.at <= event.at) i = m + 1; else j = m; } events.splice(i, 0, event); };
  const first: [number, number][] = files ? framesOf(files) : [[70, 0], [90, 0]];
  let [now, free, disk, back, next, read, heard, told, newest, file, timer] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, false];
  free = picture * 8 / kbps;
  // When the line has passed so many bytes that begin at `from`, also when it falls meanwhile.
  const passes = (from: number, bytes: number) => {
    const whole = from + bytes * 8 / kbps;
    if (!falls || whole <= falls[0]) return whole;
    return Math.max(from, falls[0]) + (bytes * 8 - Math.max(0, falls[0] - from) * kbps) / falls[1];
  };
  const waits: number[] = [];
  for (;;) {
    for (;;) {
      const [bytes, once] = first.at(-1) ?? [FRAMES[next % FRAMES.length]!, 0];
      if (!window.room(bytes) || heard < once) break;
      if (!first.pop()) next++;
      window.sent(bytes, now);
      free = passes(Math.max(free, now), bytes + 33);
      put({ at: free + way / 2 + (now > 30_000 ? longer : 0), what: "arrives", bytes });
    }
    const event = events.shift();
    if (!event || event.at >= end) break;
    now = event.at;
    let tell = false;
    if (event.what === "mouse") { if (now > settled) waits.push(Math.max(0, free - now)); }
    else if (event.what === "arrives") {
      if (diskKbps) disk = Math.max(disk, now) + event.bytes! * 8 / diskKbps;
      put({ at: diskKbps ? disk : now, what: "read", bytes: event.bytes });
    } else if (event.what === "read") {
      read += event.bytes!;
      newest = now;
      if (now > settled) file += event.bytes!;
      tell = read - told >= 8192;
      if (!tell && !timer) { timer = true; put({ at: now + 100, what: "tell" }); }
    } else if (event.what === "tell") { timer = false; tell = read > told; }
    else { heard = event.bytes!; window.read(heard, event.clock!, now); }
    if (tell) {
      told = read;
      back = Math.max(back, now + way / 2 + late * (now % 1000) / 1000);
      // The other clock began at another time.
      put({ at: back, what: "word", bytes: read, clock: Math.floor(newest) + 777 });
    }
  }
  waits.sort((a, b) => a - b);
  return { average: waits.reduce((a, b) => a + b, 0) / waits.length, most: waits[Math.floor(waits.length * 0.95)]!, longest: waits.at(-1)!, late: waits.filter((ms) => ms > 1500).length * 50, share: file * 800 / ((diskKbps || kbps) * (end - settled)) };
}

const beside: [string, (line: On) => Partial<On>][] = [
  ["a free line", () => ({})], ["words 300 ms late", () => ({ late: 300 })], ["words 600 ms late", () => ({ late: 600 })],
  ["a way that becomes 300 ms longer", () => ({ longer: 300 })], ["a slow disk", ({ kbps }) => ({ diskKbps: kbps / 2 })],
];
describe("a file leaves room for the mouse and still uses the line", () => {
  it.each([300, 1000, 4000, 20_000].flatMap((kbps) => [20, 60, 150].flatMap((way) => beside.map(([name, more]) => [kbps, way, name, more] as const))))("%i kbit/s, %i ms there and back, %s", (kbps, way, name, more) => {
    const { average, most, share } = onALine({ kbps, way, ...more({ kbps, way }) });
    console.log(`${kbps} kbit/s, ${way} ms, ${name}: ${average.toFixed()} ms more, ${most.toFixed()} for 95 of 100, ${share.toFixed()} %`);
    // Two pieces are all that the smallest window has: on the slowest line that is not enough when the word about them comes late.
    expect(share).toBeGreaterThanOrEqual(kbps === 300 ? 45 : 70);
    expect(average).toBeLessThanOrEqual(400);
    expect(most).toBeLessThanOrEqual(800);
  });
});

const mixes: [string, [number, number][]][] = [
  ["100 of 5 KB", [[100, 5000]]], ["400 of 5 KB", [[400, 5000]]], ["1,000 of 5 KB", [[1000, 5000]]], ["400 of 8 KB", [[400, 8000]]],
  ["a big one, then 400 of 5 KB", [[1, 5_000_000], [400, 5000]]], ["400 of 5 KB and a big one, twice", [[400, 5000], [1, 3_000_000], [400, 5000]]],
];
describe("many small files do not fill the line for the next big one", () => {
  it.each([1000, 4000].flatMap((kbps) => mixes.map(([name, files]) => [kbps, name, files] as const)))("%i kbit/s, %s", (kbps, name, files) => {
    const { average, most, longest } = onALine({ kbps, way: 60, files });
    console.log(`${kbps} kbit/s, ${name}, then a big one: ${average.toFixed()} ms more, ${most.toFixed()} for 95 of 100, ${longest.toFixed()} at most`);
    expect(longest).toBeLessThanOrEqual(1000);
  });
});

// What is on the line then has to pass, but the old large window must not fill it a second time. That it also falls
// while the line is being emptied for a new stretch must cost no more.
it.each([[20_000, 1000, 60, 6000], [50_000, 2000, 150, 12_000]] as const)("a line that falls from %i to %i kbit/s is not filled a second time, %i ms there and back", (kbps, to, way, limit) => {
  // The moment moves over a whole stretch.
  const late = Array.from({ length: 60 }, (_, n) => onALine({ kbps, way, falls: [62_000 + n * 500, to] }).late);
  console.log(`${kbps} to ${to} kbit/s, ${way} ms: over 1.5 s late for ${Math.max(...late)} ms at most, when it falls at ${62_000 + late.indexOf(Math.max(...late)) * 500} ms`);
  expect(Math.max(...late)).toBeLessThanOrEqual(limit);
}, 30_000);

// The first pieces waited behind the picture, and that wait must not be taken for the way for long.
describe("a file that began behind a big picture does not stay in front of the mouse", () => {
  it.each([500, 1000, 2000].flatMap((kbps) => [20, 60, 150].flatMap((way) => [75_000, 200_000].map((picture) => [kbps, way, picture] as const))))("%i kbit/s, %i ms there and back, %i bytes", (kbps, way, picture) => {
    const { average, most, share } = onALine({ kbps, way, picture });
    console.log(`${kbps} kbit/s, ${way} ms, behind ${picture} bytes: ${average.toFixed()} ms more, ${most.toFixed()} for 95 of 100, ${share.toFixed()} %`);
    expect(share).toBeGreaterThanOrEqual(70);
    expect(average).toBeLessThanOrEqual(300);
    expect(most).toBeLessThanOrEqual(550);
  });
});
