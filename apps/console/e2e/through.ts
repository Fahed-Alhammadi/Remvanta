// What tunnel.spec.ts, moves.spec.ts and reload.spec.ts share: signing in, the lines that scripts/e2e-tunnel.sh can
// make slow or cut, and what is seen and heard in the page.
import { expect } from "@playwright/test";
import type { Browser, BrowserContext, Locator, Page } from "@playwright/test";
import { createHmac } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const env = (name: string) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set: run this test through scripts/e2e-tunnel.sh`);
  return value;
};
export const work = env("REMVANTA_E2E_WORK");
/** The long form, by hand before a release. */
export const long = Boolean(process.env.REMVANTA_E2E_LONG);
export const chrome = process.env.REMVANTA_E2E_BROWSER !== "firefox";

export const nap = (ms: number) => new Promise((r) => setTimeout(r, ms));
/** The middle one, and the one that 95 of 100 stay under. */
export const spread = (all: number[]) => {
  const sorted = all.map(Math.round).sort((a, b) => a - b);
  return { middle: sorted[sorted.length >> 1]!, most: sorted[Math.floor(sorted.length * 0.95)]! };
};

// ---------------------------------------------------------------- signing in

/** RFC 6238 code for a base32 secret. */
function totp(secret: string, at: number): string {
  let bits = "";
  for (const ch of secret.replace(/=+$/, "")) bits += "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".indexOf(ch).toString(2).padStart(5, "0");
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(at / 30000)));
  const mac = createHmac("sha1", Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)))).update(counter).digest();
  return String((mac.readUInt32BE(mac[mac.length - 1]! & 15) & 0x7fffffff) % 1_000_000).padStart(6, "0");
}

// The server takes each code once, and something else may have used the one of now.
let lastStep = Math.floor(Date.now() / 30000);
async function freshCode(): Promise<string> {
  for (;; await nap(500)) {
    const step = Math.floor(Date.now() / 30000);
    if (step <= lastStep) continue;
    lastStep = step;
    return totp(env("REMVANTA_E2E_TOTP"), Date.now());
  }
}

/** What the pages wrote down as errors. */
export const problems: string[] = [];

/** A page of a new browser profile, signed in. The first one signs in, the others get its cookies: each code is good only once. */
export async function signedIn(browser: Browser): Promise<Page> {
  const cookies = join(tmpdir(), "signed-in.json");
  const again = existsSync(cookies);
  const context = await browser.newContext(again ? { storageState: cookies } : {});
  if (chrome) await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await context.addInitScript(listen);
  context.on("page", (p) => {
    // A refused request is logged by the browser as a failed load, and so is a line that is cut. Firefox also says when WebRTC finds no way.
    p.on("console", (m) => { if (m.type() === "error" && !/Failed to load resource|WebSocket|can.t establish a connection|was interrupted|ICE failed/.test(m.text())) problems.push(m.text()); });
    p.on("pageerror", (e) => problems.push(String(e)));
  });
  const page = await context.newPage();
  await page.goto("/devices");
  if (!again) {
    await page.getByLabel("Username or email").fill("admin");
    await page.getByLabel("Password").fill(env("REMVANTA_E2E_PASSWORD"));
    await page.getByRole("button", { name: "Sign in" }).click();
    await page.getByLabel("Code from your authenticator app").fill(await freshCode());
    await page.getByRole("button", { name: "Verify" }).click();
  }
  await expect(page.getByRole("heading", { name: "Devices", level: 1 })).toBeVisible();
  if (!again) await context.storageState({ path: cookies });
  return page;
}

/** What this browser keeps about a computer: whether its sound is wanted, and "Always through the server". */
export async function wishes(page: Page, name: string, wish: { sound?: boolean; always?: boolean }) {
  const id = /[0-9a-f-]{36}/.exec(await address(page, name))![0];
  await page.evaluate(([id, sound, always]) => {
    localStorage.setItem("remvanta.sound", sound ? "on" : "off");
    if (always) localStorage.setItem(`remvanta.always-server.${id}`, "on"); else localStorage.removeItem(`remvanta.always-server.${id}`);
  }, [id, wish.sound === true, wish.always === true] as const);
}
const address = async (page: Page, name: string) => (await page.getByRole("row").filter({ hasText: name }).getByRole("link", { name: "Connect" }).getAttribute("href"))!;

/** Opens a computer in a page of its own, until its identity is checked or `done` is there. */
export async function open(page: Page, name: string, done?: (p: Page) => Locator): Promise<Page> {
  const to = await address(page, name);
  const p = await page.context().newPage();
  await p.goto(to);
  const there = done?.(p) ?? p.getByText(/^Encrypted · /);
  const confirm = p.getByRole("dialog", { name: "Confirm it is you" });
  await expect(confirm.or(there).first()).toBeVisible({ timeout: 60_000 });
  if (await confirm.isVisible()) {
    await confirm.getByLabel("Code from your authenticator app").fill(await freshCode());
    await confirm.getByRole("button", { name: "Confirm" }).click();
    await expect(there.first()).toBeVisible({ timeout: 60_000 });
  }
  return p;
}

/** Ends what is open on the other pages, so that the next test finds the computers free. */
export async function closeAll(page: Page) {
  for (const p of page.context().pages()) {
    if (p === page) continue;
    const stop = p.getByRole("button", { name: "Disconnect" });
    if (await stop.isVisible().catch(() => false)) {
      await stop.click();
      await expect(p.getByRole("heading", { name: "You disconnected" })).toBeVisible();
    }
    await p.close();
  }
}

/** For a failure: what stands on the pages, and what they wrote down. */
export async function tell(context: BrowserContext) {
  for (const p of context.pages()) {
    const text = await p.locator("body").innerText({ timeout: 2000 }).catch(String);
    console.log(`---- ${new URL(p.url()).pathname}\n${text.replace(/\n\s*\n/g, "\n").slice(0, 1500)}`);
  }
  console.log("---- errors the pages wrote down", problems);
}

// ---------------------------------------------------------------- the lines

/** Makes the line to the computers slow, in kbit/s and ms there and back. Nothing: as fast as it goes. */
export async function line(rate = 0, way = 0) {
  const file = join(work, "line", "pc.json");
  const want = JSON.stringify({ up: rate, down: rate, way });
  writeFileSync(file, want);
  await expect.poll(() => readFileSync(`${file}.now`, "utf8"), { intervals: [50] }).toBe(want);
}

/** Cuts the browser off (`web`), the computers (`pc`), or the way between the two (`direct`). */
export async function net(which: "web" | "pc" | "direct", how: "open" | "cut" | "reset") {
  const file = join(work, "line", which);
  writeFileSync(file, `${how}\n`);
  await expect.poll(() => readFileSync(`${file}.now`, "utf8").trim(), { intervals: [20] }).toBe(how);
}

/** The proxy gets another configuration and reads it, as when its owner adds a site. */
export async function reread() {
  const file = join(work, "line", "reread");
  const want = String(Date.now());
  writeFileSync(file, want);
  await expect.poll(() => (existsSync(`${file}.now`) ? readFileSync(`${file}.now`, "utf8").trim() : ""), { intervals: [20] }).toBe(want);
}

const lines = (name: string) => (existsSync(join(work, name)) ? readFileSync(join(work, name), "utf8").split("\n").filter(Boolean) : []);
/** The input that Den PC wrote down, one message a line. */
export const input = () => lines("den-input.log");
/** What a computer said. */
export const said = (computer: "den" | "screen") => lines(`${computer}.log`);
const newest = () => /^([0-9a-f-]{36})\|(.*)$/.exec(lines("routes.log").at(-1) ?? "") ?? ["", "", ""];
/** The newest session at the server: its state, and the route that the computer and the page gave. */
export const route = () => newest()[2]!;
/** Its id. The page begins a new session by itself when the one before broke off, and that looks the same. */
export function session(): string {
  const id = newest()[1]!;
  expect(id, "the server's newest session").not.toBe("");
  return id;
}
/** The memory of everything, in KB: the agent, the server, and the largest process of the browser that has a page in it. */
export function memory() {
  const all = { den: [] as number[], server: [] as number[], page: [] as number[] };
  let at = "";
  for (const row of lines("memory.log")) {
    const [, time, box, rss, args] = /^(\d+) (\w+)\s+(\d+) (.*)$/.exec(row) ?? [];
    if (!args) continue;
    if (box === "pc" && args.includes("/work/den ")) all.den.push(Number(rss));
    if (box === "server" && /^(\S*\/)?remvanta serve/.test(args)) all.server.push(Number(rss));
    if (box !== "web" || !/type=renderer|-contentproc/.test(args)) continue;
    if (time !== at) all.page.push(0);
    at = time!;
    all.page.push(Math.max(all.page.pop()!, Number(rss)));
  }
  return all;
}

// ---------------------------------------------------------------- what is seen

export const canvas = (p: Page) => p.locator("canvas[role=img]");
export const through = (p: Page) => p.getByRole("region", { name: "The computer's screen" }).getByText("Through the server (443)");
export const direct = (p: Page) => p.getByRole("region", { name: "The computer's screen" }).getByText("Direct", { exact: true });

/** The place on the page of a point of the remote screen, 0 to 1 each way. */
export async function at(screen: Locator, x: number, y: number): Promise<[number, number]> {
  return screen.evaluate((e: HTMLCanvasElement | HTMLVideoElement, [x, y]) => {
    const [w, h] = e instanceof HTMLVideoElement ? [e.videoWidth, e.videoHeight] : [e.width, e.height];
    const box = e.getBoundingClientRect();
    const scale = Math.min(box.width / w, box.height / h);
    return [box.x + (box.width - w * scale) / 2 + x * w * scale, box.y + (box.height - h * scale) / 2 + y * h * scale];
  }, [x, y] as const);
}

/** New pictures a second, by the block that moves in the drawn picture. */
export const moving = (p: Page, seconds = 2) => canvas(p).evaluate(async (c: HTMLCanvasElement, s) => {
  const context = c.getContext("2d")!;
  let before = "";
  let n = 0;
  const end = performance.now() + s * 1000;
  while (performance.now() < end) {
    const now = Array.from(context.getImageData(110, 476, 600, 1).data).join();
    if (now !== before) n++;
    before = now;
    await new Promise((r) => requestAnimationFrame(r));
  }
  return Math.round(n / s);
}, seconds);

/** Types a letter in the editor on Screen PC and gives the time until it is seen here. */
export async function letter(p: Page, key: string): Promise<number> {
  // First it listens for the key, and only then is it pressed.
  await canvas(p).evaluate((c: HTMLCanvasElement) => { (globalThis as unknown as { letter: Promise<number> }).letter = new Promise<number>((done, failed) => {
    const context = c.getContext("2d")!;
    // The text of the editor. A letter is a few pixels that become dark: finer pictures of what was there change less.
    const look = () => context.getImageData(110, 130, 880, 440).data;
    let before: Uint8ClampedArray | undefined;
    let pressed = 0;
    addEventListener("keydown", () => { before = look(); pressed = performance.now(); }, { once: true, capture: true });
    const frame = () => {
      if (before) {
        const now = look();
        let changed = 0;
        for (let i = 1; i < now.length; i += 4) if (Math.abs(now[i]! - before[i]!) > 80) changed++;
        if (changed >= 6) return done(performance.now() - pressed);
        if (performance.now() - pressed > 20_000) return failed(new Error("the letter was never seen"));
      }
      requestAnimationFrame(frame);
    };
    frame();
  }); });
  await p.keyboard.press(key);
  return p.evaluate(() => (globalThis as unknown as { letter: Promise<number> }).letter);
}

// ---------------------------------------------------------------- what is heard

interface Ear { samples: Float32Array[]; analyser: AnalyserNode; context: AudioContext }
/** Runs in each page first: listens beside the speakers, to everything that the page's own player gives them. */
function listen() {
  const g = globalThis as unknown as { ear?: Ear };
  const real = AudioNode.prototype.connect as (this: AudioNode, ...a: unknown[]) => unknown;
  (AudioNode.prototype as unknown as { connect: unknown }).connect = function (this: AudioNode, to: AudioNode, ...rest: unknown[]) {
    if (to === this.context.destination && this instanceof AudioWorkletNode) {
      const context = this.context as AudioContext;
      const analyser = context.createAnalyser();
      analyser.fftSize = 4096;
      const script = context.createScriptProcessor(4096, 1, 1);
      const samples: Float32Array[] = [];
      script.onaudioprocess = (e) => { samples.push(e.inputBuffer.getChannelData(0).slice()); if (samples.length > 200) samples.shift(); };
      real.call(this, analyser);
      real.call(this, script);
      real.call(script, context.destination);
      g.ear = { samples, analyser, context };
    }
    return real.call(this, to, ...rest);
  };
}

/** The pitch of what the page's player plays now, 0 for silence. */
export const pitch = (p: Page) => p.evaluate(() => {
  const ear = (globalThis as unknown as { ear?: Ear }).ear;
  if (ear?.context.state !== "running") return 0;
  const now = new Float32Array(4096);
  ear.analyser.getFloatTimeDomainData(now);
  const ups: number[] = [];
  for (let i = 1; i < now.length; i++) if (now[i - 1]! < 0 && now[i]! >= 0) ups.push(i - now[i]! / (now[i]! - now[i - 1]!));
  return ups.length > 2 && Math.max(...now) > 0.05 ? Math.round(((ups.length - 1) * ear.context.sampleRate) / (ups.at(-1)! - ups[0]!)) : 0;
});

/**
 * About what Firefox says as `outputLatency` here, in seconds. It is never asked for it, nor for `getOutputTimestamp()`:
 * Firefox 162 on Linux can stand still for ever in both while its sound starts, and the page with it (seen in 8 and 9 of 15
 * new browsers on an empty page). Neither belongs in the product's page.
 */
const FIREFOX_LATENCY = 0.045;

/**
 * How many ms after it was made the sound is played, from a computer that plays `--audio-clock`: 400 Hz, and
 * 100 more for each second of the clock, again and again after 20 s. Undefined when there is no clear tone now.
 */
export const late = (p: Page) => p.evaluate((latency) => {
  const ear = (globalThis as unknown as { ear?: Ear }).ear;
  if (ear?.context.state !== "running") return undefined;
  const { analyser, context } = ear;
  const now = new Float32Array(4096);
  analyser.getFloatTimeDomainData(now);
  // The pitch is that of the middle of these samples, and they are heard a moment later.
  const at = Date.now() / 1000 - now.length / 2 / context.sampleRate + (latency ?? (context.outputLatency || 0)) + context.baseLatency;
  const ups: number[] = [];
  for (let i = 1; i < now.length; i++) if (now[i - 1]! < 0 && now[i]! >= 0) ups.push(i - now[i]! / (now[i]! - now[i - 1]!));
  if (ups.length < 3 || now.filter((v) => Math.abs(v) < 1e-4).length > now.length / 50) return undefined;
  const hertz = ((ups.length - 1) * context.sampleRate) / (ups.at(-1)! - ups[0]!);
  const behind = ((((at % 20) - (hertz - 400) / 100) % 20) + 20) % 20;
  // Where the pitch falls back to 400 Hz there are two in the samples.
  return behind < 15 ? Math.round(behind * 1000) : undefined;
}, chrome ? undefined : FIREFOX_LATENCY);

/** How much of what was played since the last call was silence, in percent. */
export const silence = (p: Page) => p.evaluate(() => {
  const all = (globalThis as unknown as { ear: Ear }).ear.samples.splice(0);
  let quiet = 0;
  for (const samples of all) for (const v of samples) if (Math.abs(v) < 1e-4) quiet++;
  return Math.round((quiet / (all.length * 4096)) * 1000) / 10;
});
