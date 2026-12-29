// A session that moves between WebRTC and the tunnel through the server, again and again. Run by
// scripts/e2e-tunnel.sh: here the browser and the computer have a network in common, and that way is cut
// and mended. The page watches itself all the time: what is seen, and what is heard of each path.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { at, closeAll, direct, long, moving, nap, net, open, pitch, problems, route, signedIn, spread, tell, through, wishes } from "./through";

test.describe.configure({ mode: "serial" });
let page: Page;
test.beforeAll(async ({ browser }) => { page = await signedIn(browser); });
test.afterEach(async ({}, info) => {
  if (info.status !== info.expectedStatus) await tell(page.context());
  await net("direct", "open");
  await closeAll(page);
});

interface Seen { black: number; still: number; both: number; silent: number; sources: Record<string, number> }

/** Looks at the picture that is shown and listens to both players, 25 times a second. */
const watch = (p: Page) => p.evaluate(() => {
  const g = globalThis as unknown as { ear?: { analyser: AnalyserNode; context: AudioContext }; seen: Seen; restart: () => void };
  interface Seen { black: number; still: number; both: number; silent: number; sources: Record<string, number> }
  const video = document.querySelector("video")!;
  const canvas = document.querySelector("canvas")!;
  const small = new OffscreenCanvas(150, 20).getContext("2d", { willReadFrequently: true })!;
  const context = new AudioContext();
  let stream: MediaProvider | null = null;
  let heard: AnalyserNode | undefined;
  const loud = (analyser?: AnalyserNode) => {
    if (!analyser || analyser.context.state !== "running") return false;
    const now = new Float32Array(1024);
    analyser.getFloatTimeDomainData(now);
    return Math.max(...now) > 0.02;
  };
  let picture = "";
  const since: Record<"black" | "still" | "both" | "silent", number | undefined> = { black: undefined, still: undefined, both: undefined, silent: undefined };
  const keep = (what: keyof typeof since, is: boolean) => {
    const now = performance.now();
    if (!is) { since[what] = undefined; return; }
    since[what] ??= now;
    g.seen[what] = Math.max(g.seen[what], Math.round(now - since[what]));
  };
  g.restart = () => {
    g.seen = { black: 0, still: 0, both: 0, silent: 0, sources: {} };
    for (const what of Object.keys(since) as (keyof typeof since)[]) since[what] = undefined;
  };
  g.restart();
  setInterval(() => {
    const shown = [canvas, video].find((e) => !e.classList.contains("hidden") && e.getAttribute("aria-hidden") !== "true");
    let light = 0;
    let now = "";
    if (shown && (shown === video ? video.videoWidth : canvas.width)) {
      small.clearRect(0, 0, 150, 20);
      small.drawImage(shown, 0, 0, 150, 18);
      // The row in which a block moves.
      small.drawImage(shown, 110, 476, 600, 1, 0, 19, 150, 1);
      const data = small.getImageData(0, 0, 150, 20).data;
      for (let i = 0; i < 150 * 18 * 4; i += 28) light += data[i + 1]! > 40 ? 1 : 0;
      now = data.slice(150 * 19 * 4).join();
    }
    const source = shown === video ? "video" : shown === canvas ? "canvas" : "nothing";
    g.seen.sources[source] = (g.seen.sources[source] ?? 0) + 1;
    keep("black", light < 50);
    keep("still", now === picture);
    picture = now;
    if (video.srcObject !== stream) {
      stream = video.srcObject;
      heard = undefined;
    }
    if (!heard && stream instanceof MediaStream && stream.getAudioTracks().length) {
      heard = context.createAnalyser();
      context.createMediaStreamSource(stream).connect(heard);
      (globalThis as unknown as { heard: AnalyserNode }).heard = heard;
    }
    const [there, here] = [!video.muted && loud(heard), loud(g.ear?.analyser)];
    keep("both", there && here);
    keep("silent", !there && !here);
  }, 40);
});
const seen = (p: Page) => p.evaluate(() => { const g = globalThis as unknown as { seen: Seen; restart: () => void }; const { seen } = g; g.restart(); return seen; });

test("from WebRTC to the server and back", async () => {
  const times = long ? 20 : 3;
  test.setTimeout((times * 25 + 120) * 1000);
  await wishes(page, "Den PC", { sound: true });
  const p = await open(page, "Den PC");
  await expect(direct(p)).toBeVisible({ timeout: 40_000 });
  await p.getByRole("heading", { name: "Den PC" }).click();
  await watch(p);
  await expect.poll(route).toBe("CONNECTED|direct|direct");
  await nap(2000);
  // The watcher itself: it notices a picture that is hidden, and a sound that is played twice.
  await seen(p);
  await p.evaluate(async () => {
    const g = globalThis as unknown as { ear?: unknown; heard: AnalyserNode };
    const { ear } = g;
    const { classList } = document.querySelector("video")!;
    g.ear = { analyser: g.heard, context: g.heard.context };
    classList.add("hidden");
    await new Promise((r) => setTimeout(r, 400));
    classList.remove("hidden");
    g.ear = ear;
  });
  const check = await seen(p);
  expect(check.black).toBeGreaterThan(200);
  expect(check.both).toBeGreaterThan(200);
  const all = { away: [] as number[], back: [] as number[], still: [] as number[], black: [] as number[], both: [] as number[], silent: [] as number[] };
  const note = (s: Seen) => { for (const what of ["still", "black", "both", "silent"] as const) all[what].push(s[what]); };
  for (let i = 1; i <= times; i++) {
    let t = Date.now();
    await net("direct", "cut");
    await expect(through(p)).toBeVisible({ timeout: 30_000 });
    all.away.push(Date.now() - t);
    await expect(direct(p)).toHaveCount(0);
    await expect.poll(route, { intervals: [100] }).toBe("CONNECTED|server|server");
    expect(await moving(p, 1)).toBeGreaterThan(5);
    await expect.poll(() => pitch(p)).toBe(440);
    note(await seen(p));
    t = Date.now();
    await net("direct", "open");
    await expect(direct(p)).toBeVisible({ timeout: 30_000 });
    all.back.push(Date.now() - t);
    await expect(through(p)).toHaveCount(0);
    await expect.poll(route, { intervals: [100] }).toBe("CONNECTED|direct|direct");
    await expect.poll(() => pitch(p)).toBe(0);
    await nap(1500);
    const back = await seen(p);
    note(back);
    expect(back.sources["video"]).toBeGreaterThan(10);
  }
  const say = (what: string, list: number[]) => { const { middle } = spread(list); console.log(`${what}: ${middle} ms in the middle, at most ${Math.max(...list)}`); };
  console.log(`${times} times there and back`);
  say("on the server's way after the cut", all.away);
  say("on WebRTC after it was mended", all.back);
  say("longest time with the same picture", all.still);
  say("longest time without a picture", all.black);
  say("longest time with both sounds", all.both);
  say("longest silence", all.silent);
  expect(Math.max(...all.black)).toBeLessThan(1000);
  // One look apart: the two were asked one after the other.
  expect(Math.max(...all.both)).toBeLessThan(100);
  // The page leaves WebRTC when nothing came by it for 2.5 s. The browser needs 5 to 10 s to notice it.
  expect(Math.max(...all.still)).toBeLessThan(5000);
  expect(Math.max(...all.silent)).toBeLessThan(5000);
  await p.mouse.click(...await at(p.locator("video"), 0.5, 0.5));
  expect(problems).toEqual([]);
});

test("a browser that cannot decode the picture says so, and WebRTC goes on", async () => {
  await wishes(page, "Den PC", { always: true });
  await page.context().addInitScript(() => { delete (globalThis as { VideoDecoder?: unknown }).VideoDecoder; });
  const p = await open(page, "Den PC");
  await expect(p.getByText("You chose to always go through the server, but this browser cannot show a picture that comes that way.")).toBeVisible({ timeout: 40_000 });
  await expect(direct(p)).toBeVisible();
  await expect(p.locator("video")).toBeVisible();
  await expect(through(p)).toHaveCount(0);
});
