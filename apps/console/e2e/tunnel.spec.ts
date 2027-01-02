// A session that goes through the server alone, over port 443 of a reverse proxy. Run by
// scripts/e2e-tunnel.sh, which says how the browser and the computers are kept apart.
//
//   Den PC:    a drawn picture, a tone, and a list of the input it is given.
//   Screen PC: a real X11 screen with an editor on it, which gets the input for real.
//   Film PC:   a drawn picture that is all in motion, and a tone that says when it was made.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { createHash } from "node:crypto";
import { createReadStream, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { at, canvas, chrome, closeAll, input, late, letter, line, long, memory, moving, nap, net, open, pitch, problems, route, said, session, signedIn, silence, spread, tell, through, wishes, work } from "./through";

test.describe.configure({ mode: "serial" });
let page: Page;
test.beforeAll(async ({ browser }) => { page = await signedIn(browser); });
test.afterEach(async ({}, info) => {
  if (info.status !== info.expectedStatus) await tell(page.context());
  await line();
  for (const which of ["web", "pc"] as const) await net(which, "open");
  await closeAll(page);
});

const digest = async (file: string) => {
  const hash = createHash("sha256");
  for await (const piece of createReadStream(file)) hash.update(piece as Buffer);
  return hash.digest("hex");
};
const disk = join(work, "disk");
/**
 * How long the picture may need after a line is mended. After 30 s without a way the session ends and the page
 * begins a new one, so with the time of the cut this has to be well under that.
 */
const BACK = 15_000;

async function files(p: Page) {
  await p.getByRole("button", { name: "Get files" }).click();
  const panel = p.getByRole("region", { name: "Files" });
  await panel.getByRole("button", { name: "Home", exact: true }).click();
  await panel.getByRole("button", { name: "disk", exact: true }).click();
  // Until it is open, a file would go to the folder before.
  await expect(panel.getByText("big.bin", { exact: true })).toBeVisible();
  const there = panel.getByText("On that computer", { exact: true });
  return {
    /** Fetches a file. `path` gives the name of the copy here once it has come. */
    fetch: async (name: string) => {
      const coming = p.waitForEvent("download", { timeout: 120_000 });
      await panel.getByRole("button", { name: `Download ${name}` }).click();
      return { path: async () => (await coming).path() };
    },
    send: async (file: string | { name: string; mimeType: string; buffer: Buffer }) => {
      const before = await there.count();
      await panel.locator("input[type=file]:not([data-folder])").setInputFiles(file as string);
      return { arrived: async () => (await there.count()) > before };
    },
    close: () => panel.getByRole("button", { name: "Close files" }).click(),
  };
}

test("everything a session has goes through port 443", async () => {
  await wishes(page, "Den PC", { sound: true });
  const began = Date.now();
  const p = await open(page, "Den PC");
  await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
  const first = Date.now() - began;
  await expect(through(p)).toBeVisible();
  await expect.poll(route).toBe("CONNECTED|server|server");
  // The first seconds are slower on a busy machine, so they are only written down. What counts is the rate after them.
  const start = await moving(p, 3);
  const pictures = await moving(p, 6);
  console.log(`first picture after ${first} ms, ${start} pictures a second at the start, ${pictures} after that`);
  expect(pictures).toBeGreaterThan(15);

  // The mouse and the keyboard.
  await p.mouse.click(...await at(canvas(p), 0.25, 0.75));
  await expect.poll(() => input().filter((l) => l.includes('"button"')).length).toBe(2);
  const press = JSON.parse(input().find((l) => l.includes('"button"'))!) as { button: string; x: number; y: number };
  expect([press.button, Math.round(press.x * 100), Math.round(press.y * 100)]).toEqual(["left", 25, 75]);
  await p.keyboard.type("hi", { delay: 30 });
  await p.mouse.wheel(0, 120);
  await expect.poll(() => input().some((l) => l.includes('"scroll"'))).toBe(true);
  expect(input().filter((l) => l.includes('"key"')).map((l) => JSON.parse(l) as { code: string; down: boolean }).map((k) => `${k.code}${k.down ? "+" : "-"}`)).toEqual(["KeyH+", "KeyH-", "KeyI+", "KeyI-"]);

  // The sound: that computer plays a tone of 440 Hz.
  await expect.poll(() => pitch(p), { timeout: 20_000 }).toBe(440);
  await silence(p);
  await nap(4000);
  const lost = await silence(p);
  console.log(`sound: 440 Hz, ${lost} % silence`);
  expect(lost).toBeLessThan(2);

  // The clipboard, both ways.
  await p.getByLabel("Clipboard").selectOption("Get its text");
  await expect(p.getByText("The text from that computer's clipboard is ready.")).toBeVisible();
  await p.getByRole("button", { name: "Copy that text here" }).click();
  await expect.poll(() => p.evaluate(() => navigator.clipboard.readText())).toBe("from the den");
  await p.getByLabel("Clipboard").selectOption("Send text to it");
  const send = p.getByRole("dialog", { name: "Send text to that computer" });
  await expect(send.getByLabel("Text")).toHaveValue("from the den");
  await send.getByLabel("Text").fill("from the browser, ünïcode too");
  await nap(700); // a computer answers two clipboard requests a second at most
  await send.getByRole("button", { name: "Send text" }).click();
  await expect.poll(() => readFileSync(join(work, "den-clipboard.txt"), "utf8")).toBe("from the browser, ünïcode too");

  // 50 MB each way.
  const big = await digest(join(disk, "big.bin"));
  const panel = await files(p);
  let t = Date.now();
  const copy = await (await panel.fetch("big.bin")).path();
  console.log(`50 MB from that computer in ${Date.now() - t} ms`);
  expect(await digest(copy)).toBe(big);
  writeFileSync("/tmp/sent.bin", readFileSync(copy));
  t = Date.now();
  const sent = await panel.send("/tmp/sent.bin");
  await expect.poll(sent.arrived, { timeout: 120_000 }).toBe(true);
  console.log(`50 MB to that computer in ${Date.now() - t} ms`);
  expect(await digest(join(disk, "sent.bin"))).toBe(big);
  await panel.close();
  await expect(through(p)).toBeVisible();
  expect(await pitch(p)).toBe(440);
  await p.getByRole("button", { name: "Disconnect" }).click();
  await expect(p.getByRole("heading", { name: "You disconnected" })).toBeVisible();
  expect(problems).toEqual([]);
});

test("a line that is cut lets go of a held key, and the picture comes back", async () => {
  await wishes(page, "Den PC", {});
  const p = await open(page, "Den PC");
  await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
  await expect.poll(route).toBe("CONNECTED|server|server");
  const id = session();
  // The computer lets go when it has heard nothing for 4 s, and looks once a second. When it is told that the line is closed it does so at once.
  for (const [how, limit] of [["cut", 5500], ["reset", 2000]] as const) {
    await p.mouse.click(...await at(canvas(p), 0.5, 0.5));
    const before = input().length;
    const since = (what: string) => input().slice(before).some((l) => l.includes(what));
    await p.keyboard.down("KeyA");
    await expect.poll(() => since('"KeyA"')).toBe(true);
    const cut = Date.now();
    await net("web", how);
    let released = Infinity;
    // The line is back after 6 s, whatever happened.
    while (Date.now() - cut < 6000) {
      if (released === Infinity && since('"release_all"')) released = Date.now() - cut;
      await nap(20);
    }
    expect(released, `${how}: the time until the key was let go`).toBeLessThan(limit);
    await net("web", "open");
    const mended = Date.now();
    await p.keyboard.up("KeyA");
    await expect.poll(() => moving(p, 1), { timeout: BACK, intervals: [100] }).toBeGreaterThan(5);
    await expect(p.getByText("Reconnecting")).toHaveCount(0);
    await expect(through(p)).toBeVisible();
    console.log(`${how} for 6 s: the key was let go after ${released} ms, the picture moved again ${Date.now() - mended} ms after the line was back`);
    await p.mouse.click(...await at(canvas(p), 0.5, 0.5));
    await p.keyboard.press("KeyB");
    await expect.poll(() => since('"KeyB"')).toBe(true);
    await expect.poll(route).toBe("CONNECTED|server|server");
    expect(session(), "it goes on in the same session").toBe(id);
  }
});

test("a slow line: letters, and a file beside them", async () => {
  await wishes(page, "Screen PC", {});
  const p = await open(page, "Screen PC");
  await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
  // Into the editor. Its window gets the keys while the mouse is over it.
  const write = async () => { await p.mouse.click(...await at(canvas(p), 0.4, 0.5)); await nap(500); };
  const letters = async (enough: (n: number) => Promise<boolean>) => {
    const all: number[] = [];
    for (; !(await enough(all.length)); await nap(150)) all.push(await letter(p, "abcdefghikmnopqrstuvwxyz"[all.length % 24]!));
    return all;
  };
  const say = (what: string, all: number[]) => {
    const { middle, most } = spread(all);
    console.log(`${what}: a letter is seen after ${middle} ms, 95 of 100 within ${most} ms, ${all.length} letters`);
    return middle;
  };
  await write();
  say("free line", await letters(async (n) => n >= 15));
  await line(4000, 100);
  await nap(3000);
  const slow = await letters(async (n) => n >= 20);
  expect(say("4 Mbit/s and 100 ms", slow)).toBeLessThan(500);
  // Was the line slow at all? No letter is seen sooner than the way there and back takes.
  expect(Math.min(...slow)).toBeGreaterThan(100);

  const panel = await files(p);
  // At best two seconds for each MB.
  const mb = long ? 8 : 4;
  const best = mb * 2000;
  const data = Buffer.alloc(mb * 1_000_000, 7);
  let t = Date.now();
  const up = await panel.send({ name: "slow.bin", mimeType: "", buffer: data });
  await write();
  expect(say("beside a file to that computer", await letters(() => up.arrived()))).toBeLessThan(500);
  let took = Date.now() - t;
  console.log(`${mb} MB to that computer in ${took} ms, at best ${best}`);
  expect(took, "or the line was not slow").toBeGreaterThan(0.9 * best);
  t = Date.now();
  let here = false;
  const down = (await panel.fetch("slow.bin")).path().finally(() => { here = true; });
  await write();
  expect(say("beside a file from that computer", await letters(async () => here))).toBeLessThan(500);
  took = Date.now() - t;
  console.log(`${mb} MB from that computer in ${took} ms, at best ${best}`);
  expect(took, "or the line was not slow").toBeGreaterThan(0.9 * best);
  expect(await digest(await down)).toBe(createHash("sha256").update(data).digest("hex"));
  await expect(through(p)).toBeVisible();
});

test("the sound of a film on a slow line", async () => {
  await wishes(page, "Film PC", { sound: true });
  const p = await open(page, "Film PC");
  await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
  await p.mouse.click(...await at(canvas(p), 0.5, 0.5));
  await expect.poll(() => late(p), { timeout: 20_000 }).toBeDefined();
  // When the pictures were not held back beside sound, it was about 550 ms at 4 Mbit/s, and 1,060 at 1.
  // At 1 Mbit/s one picture takes 600 ms. It was up to 880 there while the rate was too high at times, and 320 to 490 since.
  for (const [rate, limit] of [[0, 250], [4000, 450], [1000, 600]] as const) {
    await line(rate, rate ? 60 : 0);
    // The computer forgets how long the way was before within 20 s, and the page has the reserve that it needed in the last 10 s.
    await nap(rate ? 30_000 : 3000);
    const listen = async () => {
      await silence(p);
      const all: number[] = [];
      for (let i = 0; i < 40; i++, await nap(200)) all.push(await late(p) ?? NaN);
      const [lost, pictures] = [await silence(p), await moving(p, 3)];
      const heard = all.filter((ms) => !Number.isNaN(ms));
      const { middle, most } = spread(heard);
      console.log(`a film at ${rate || "any"} kbit/s: its sound is ${middle} ms late, 95 of 100 within ${most} ms, ${lost} % silence, ${pictures} pictures a second`);
      expect(heard.length).toBeGreaterThan(25);
      return { middle, lost };
    };
    let { middle, lost } = await listen();
    // One late moment, up to 0.75 s (docs/features.md), stays in the page's reserve for 10 s. A delay that lasts is a fault.
    if (rate && middle >= limit && middle < 850) {
      await nap(12_000);
      ({ middle, lost } = await listen());
    }
    expect(middle).toBeLessThan(limit);
    expect(lost).toBeLessThan(5);
  }
});

test("closing the tab ends the session at once", async () => {
  await wishes(page, "Den PC", { sound: true });
  for (let i = 0; i < 4; i++) {
    const p = await open(page, "Den PC");
    await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
    await expect.poll(route).toBe("CONNECTED|server|server");
    const id = session();
    const closed = Date.now();
    await p.close();
    // Firefox can lose what the page says. Then the server waits 10 s: a proxy closes a connection with the same word.
    await expect.poll(route, { timeout: chrome ? 5000 : 13_000, intervals: [50] }).toMatch(/^ENDED/);
    console.log(`ended ${Date.now() - closed} ms after the tab was closed`);
    expect(session()).toBe(id);
  }
});

test("the capture of a real screen comes back after a pause", async () => {
  await wishes(page, "Screen PC", {});
  const p = await open(page, "Screen PC");
  await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
  const colour = (want: string) => { const file = join(work, "line", "colour"); writeFileSync(file, want); };
  /** The free part of the screen, right of the editor. */
  const seen = () => canvas(p).evaluate((c: HTMLCanvasElement) => Array.from(c.getContext("2d")!.getImageData(1150, 400, 1, 1).data).slice(0, 3).map((v) => (v > 127 ? "1" : "0")).join(""));
  const started = () => said("screen").filter((l) => l.includes("screen capture: first picture")).length;
  colour("#ff0000");
  await expect.poll(seen).toBe("100");
  await expect.poll(route).toBe("CONNECTED|server|server");
  const [before, id] = [started(), session()];
  await net("pc", "reset");
  colour("#ffff00"); // a still screen sends next to nothing, and only who sends notices that the line is gone
  await nap(5000); // the capture is let go of after 3 s without anyone who takes its pictures
  colour("#00ff00");
  await nap(2000);
  await net("pc", "open");
  const mended = Date.now();
  await expect.poll(seen, { timeout: BACK, intervals: [50] }).toBe("010");
  console.log(`what changed in the pause was seen ${Date.now() - mended} ms after the line was back`);
  expect(started()).toBe(before + 1);
  colour("#0000ff");
  await expect.poll(seen).toBe("001");
  await expect.poll(route).toBe("CONNECTED|server|server");
  expect(session(), "it goes on in the same session").toBe(id);
});

test("a browser that cannot decode the picture says so and does not hang", async () => {
  await wishes(page, "Den PC", { always: true });
  await page.context().addInitScript(() => { delete (globalThis as { VideoDecoder?: unknown }).VideoDecoder; });
  const began = Date.now();
  // There is no way for WebRTC either, so there can be no picture.
  const none = (p: Page) => p.getByRole("heading", { name: "The connection could not be made" });
  // The test before cut the line of all computers. Until this one is back, the page rightly says that it is offline.
  const offline = (p: Page) => p.getByRole("heading", { name: "That computer is offline" });
  const p = await open(page, "Den PC", (p) => none(p).or(offline(p)));
  await expect(async () => {
    if (await offline(p).isVisible()) await p.getByRole("button", { name: "Connect again" }).click();
    await expect(none(p)).toBeVisible({ timeout: 20_000 });
  }).toPass({ timeout: 90_000, intervals: [1000] });
  console.log(`it said "${(await p.locator(".stage-note").innerText()).replace(/\n+/g, " ")}" after ${Date.now() - began} ms`);
  await expect(through(p)).toHaveCount(0);
});

test("a long session does not grow", async ({ browser }) => {
  const minutes = long ? 30 : 0.75;
  test.setTimeout((minutes + 4) * 60_000);
  // A page of its own: the one before has no decoder.
  await page.context().close();
  page = await signedIn(browser);
  await wishes(page, "Den PC", { sound: true });
  const p = await open(page, "Den PC");
  await expect(canvas(p)).toBeVisible({ timeout: 30_000 });
  await p.mouse.click(...await at(canvas(p), 0.5, 0.5));
  await expect.poll(() => pitch(p), { timeout: 20_000 }).toBe(440);
  const cdp = chrome ? await page.context().newCDPSession(p) : undefined;
  const heap = async () => {
    if (!cdp) return 0;
    await cdp.send("HeapProfiler.collectGarbage");
    return Math.round((await cdp.send("Runtime.getHeapUsage")).usedSize / 1024);
  };
  const from = memory();
  const heaps = [await heap()];
  const slowest = { pictures: Infinity, silence: 0 };
  const end = Date.now() + minutes * 60_000;
  await silence(p);
  for (let round = 0; Date.now() < end; round++) {
    // Somebody uses it all the time: the mouse, some words, now and then the clipboard.
    for (let i = 0; i < 20; i++) await p.mouse.move(...await at(canvas(p), 0.2 + 0.03 * i, 0.3 + 0.02 * i));
    await p.keyboard.type("words ", { delay: 40 });
    if (round % 10 === 5) {
      await p.getByLabel("Clipboard").selectOption("Get its text");
      await expect(p.getByText("The text from that computer's clipboard is ready.")).toBeVisible();
      await p.mouse.click(...await at(canvas(p), 0.5, 0.5));
    }
    slowest.pictures = Math.min(slowest.pictures, await moving(p, 3));
    slowest.silence = Math.max(slowest.silence, await silence(p));
    expect(slowest.silence, "the silence in one round, in percent").toBeLessThan(5);
    if (round % 10 === 9) heaps.push(await heap());
    await nap(2000);
  }
  heaps.push(await heap());
  await expect(through(p)).toBeVisible();
  expect(await pitch(p)).toBe(440);
  const now = memory();
  const mean = (all: number[]) => Math.round(all.reduce((a, b) => a + b, 0) / all.length);
  console.log(`${minutes} minutes: never under ${slowest.pictures} pictures a second, at most ${slowest.silence} % silence in 6 s`);
  if (cdp) console.log("the page's own memory after a clean-up, KB:", heaps.join(" "));
  for (const who of ["den", "server", "page"] as const) {
    const all = now[who].slice(from[who].length);
    const fifth = Math.max(1, Math.floor(all.length / 5));
    // The first fifth is the start: buffers fill, code is compiled.
    const [start, end] = [mean(all.slice(fifth, 2 * fifth)), mean(all.slice(-fifth))];
    console.log(`${who}: ${all[0]} KB at first, ${start} early, ${end} at the end, most ${Math.max(...all)}`);
    expect(all.length).toBeGreaterThan(3);
    // In less than a minute only a gross leak shows.
    expect(end - start, `${who} grew`).toBeLessThan((who === "page" ? 60_000 : 20_000) * (long ? 1 : 5));
  }
  if (cdp && long) expect(heaps.at(-1)! - heaps[1]!).toBeLessThan(5_000);
  expect(slowest.pictures).toBeGreaterThan(5);
});
