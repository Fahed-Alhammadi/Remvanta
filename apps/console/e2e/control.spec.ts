// Controlling a computer from the browser, against real hosts: scripts/e2e-browser-control.sh
// starts the image and three test agents, each added with one pasted line. An agent draws a
// picture instead of capturing a screen, and writes down the input it is given: that file
// is this test's proof. The steps share one server, so they run in order in one test.
//
//   Front desk PC: someone there is asked (the agent says yes).
//   Den PC:        nobody is there, and nothing ever says yes.
//   Old laptop:    runs a version from before browsers could control.
import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import { createHash, createHmac, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const env = (name: string) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set: run this test through scripts/e2e-browser-control.sh`);
  return value;
};
const baseURL = env("REMVANTA_E2E_URL");
const password = env("REMVANTA_E2E_PASSWORD");
const ownerSecret = env("REMVANTA_E2E_TOTP");
const work = env("REMVANTA_E2E_WORK");
const shots = process.env.REMVANTA_E2E_SHOTS ?? "";
/** The computers run an app from before 0.14, which knows no way through the server. */
const older = Boolean(process.env.REMVANTA_E2E_OLD);

/** RFC 6238 code for a base32 secret, for the 30 seconds that hold `at`. */
function totp(secret: string, at: number): string {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const ch of secret.replace(/=+$/, "")) bits += alphabet.indexOf(ch).toString(2).padStart(5, "0");
  const key = Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(at / 30000)));
  const mac = createHmac("sha1", key).update(counter).digest();
  const offset = mac[mac.length - 1]! & 15;
  return String((mac.readUInt32BE(offset) & 0x7fffffff) % 1_000_000).padStart(6, "0");
}

// The server takes each code once. The script used one just before this test started, so
// the first code here waits for the next 30 seconds, and so does every later one.
const lastStep = new Map<string, number>([[ownerSecret, Math.floor(Date.now() / 30000)]]);
async function freshCode(secret: string): Promise<string> {
  for (;;) {
    const step = Math.floor(Date.now() / 30000);
    if (step > (lastStep.get(secret) ?? 0)) {
      lastStep.set(secret, step);
      return totp(secret, Date.now());
    }
    await new Promise((r) => setTimeout(r, 500));
  }
}

async function shot(page: Page, name: string) {
  if (!shots) return;
  await page.evaluate(() => document.fonts.ready);
  await expect(page.locator(".toast")).toHaveCount(0);
  await page.screenshot({ path: join(shots, name + ".png") });
}

/** The input a host wrote down, one message a line. */
function inputOf(host: string): string[] {
  const file = join(work, `${host}-input.log`);
  return existsSync(file) ? readFileSync(file, "utf8").split("\n").filter(Boolean) : [];
}
const clipboardOf = (host: string) => {
  const file = join(work, `${host}-clipboard.txt`);
  return existsSync(file) ? readFileSync(file, "utf8") : "";
};

interface Ways { pictures: string[]; labels: string[] }
/** Runs in each page first: writes down where the picture was, and what the page said about its way, each time that changed. */
function watchWays() {
  const ways: Ways = { pictures: [], labels: [] };
  (globalThis as unknown as { ways: Ways }).ways = ways;
  const add = (to: string[], what: string | undefined) => { if (what && to.at(-1) !== what) to.push(what); };
  new MutationObserver(() => {
    const picture = document.querySelector("canvas[role=img]") ? "canvas" : document.querySelector(".stage-note") ? undefined : document.querySelector("video:not(.hidden)") ? "video" : undefined;
    add(ways.pictures, picture);
    const says = document.querySelector(".session-says")?.textContent ?? "";
    add(ways.labels, ["Through the server (443)", "Through the relay", "Direct"].find((way) => says.includes(way)));
  }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
}
const waysOf = (page: Page) => page.evaluate(() => (globalThis as unknown as { ways: Ways }).ways);
/** A session starts through the server, so that there is a picture at once, and moves to WebRTC. With an older app it is WebRTC from the start. */
async function wentOver(page: Page) {
  const ways = await waysOf(page);
  expect(ways.pictures).toEqual(older ? ["video"] : ["canvas", "video"]);
  expect(ways.labels.length).toBe(older ? 1 : 2);
  expect(ways.labels[0] === "Through the server (443)").toBe(!older);
  expect(ways.labels.at(-1)).toMatch(/^(Direct|Through the relay)$/);
}

/** The remote screen over WebRTC, once a real picture arrives and keeps arriving. */
async function picture(page: Page, name: string): Promise<Locator> {
  const screen = page.locator("video");
  await expect(screen).toBeVisible({ timeout: 60_000 });
  await expect(screen).toHaveAttribute("aria-label", `Screen of ${name}`);
  await expect.poll(() => screen.evaluate((v: HTMLVideoElement) => v.videoWidth), { timeout: 30_000 }).toBeGreaterThan(300);
  const before = await screen.evaluate((v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames);
  await expect.poll(() => screen.evaluate((v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames), { timeout: 30_000 }).toBeGreaterThan(before + 5);
  // More than one colour: the black picture a host sends before it captures would not pass.
  await expect.poll(() => screen.evaluate((v: HTMLVideoElement) => {
    const canvas = document.createElement("canvas");
    canvas.width = v.videoWidth;
    canvas.height = v.videoHeight;
    const ctx = canvas.getContext("2d")!;
    ctx.drawImage(v, 0, 0);
    const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
    const colours = new Set<number>();
    for (let i = 0; i < data.length; i += 4 * 499) colours.add(((data[i]! >> 4) << 8) | ((data[i + 1]! >> 4) << 4) | (data[i + 2]! >> 4));
    return colours.size;
  }), { timeout: 30_000 }).toBeGreaterThan(1);
  return screen;
}

interface Live { route: string; controller_platform: string; granted_capabilities: string[]; unattended: boolean; host_device_name?: string }
/** Drops a file from this computer on the remote screen, as a person drags it there. */
const drop = (page: Page, name: string, text: string) => page.locator(".stage").evaluate((stage, [name, text]) => {
  const data = new DataTransfer();
  data.items.add(new File([text!], name!));
  for (const type of ["dragover", "drop"]) stage.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data }));
}, [name, text]);

const liveSessions = async (page: Page) =>
  ((await (await page.request.get("/api/v1/sessions?state=CONNECTED")).json()) as { items: Live[] }).items;

test("app computers are controlled from the browser, with nobody there", async ({ page, browser }) => {
  const problems: string[] = [];
  const watch = (p: Page) => {
    // A refused request is logged by the browser as a failed load; anything else, such as a
    // picture or style the content rules block, is a problem.
    p.on("console", (m) => { if (m.type() === "error" && !m.text().startsWith("Failed to load resource")) problems.push(m.text()); });
    p.on("pageerror", (e) => problems.push(String(e)));
  };
  watch(page);
  await page.context().addInitScript(watchWays);
  /** Presses Connect, which opens the computer in a window of its own. */
  const openScreen = async (from: Page, link: Locator) => {
    const [opened] = await Promise.all([from.waitForEvent("popup"), link.click()]);
    watch(opened);
    return opened;
  };
  const signIn = async (p: Page, name: string, pass: string, secret: string) => {
    await p.getByLabel("Username or email").fill(name);
    await p.getByLabel("Password").fill(pass);
    await p.getByRole("button", { name: "Sign in" }).click();
    await p.getByLabel("Code from your authenticator app").fill(await freshCode(secret));
    await p.getByRole("button", { name: "Verify" }).click();
  };
  /** A browser is registered once. If the server wants a fresh proof for anything, give it. */
  const settle = async (p: Page, secret: string, done: Locator, timeout = 60_000) => {
    const confirm = p.getByRole("dialog", { name: "Confirm it is you" });
    await expect(confirm.or(done).first()).toBeVisible({ timeout });
    if (await confirm.isVisible()) {
      await confirm.getByLabel("Code from your authenticator app").fill(await freshCode(secret));
      await confirm.getByRole("button", { name: "Confirm" }).click();
      await expect(done.first()).toBeVisible({ timeout });
    }
  };

  // ---- the owner signs in and sees the three computers, and who would be asked
  await page.goto("/devices");
  await signIn(page, "admin", password, ownerSecret);
  await expect(page.getByRole("heading", { name: "Devices", level: 1 })).toBeVisible();
  const row = (name: string) => page.getByRole("row").filter({ hasText: name });
  await expect(row("Front desk PC")).toContainText("Someone there is asked");
  await expect(row("Den PC")).toContainText("Nobody is asked");
  await expect(row("Front desk PC").getByRole("link", { name: "Connect" })).toBeVisible();
  await expect(row("Old laptop").getByRole("link", { name: "Watch" })).toBeVisible();
  await expect(row("Old laptop").getByRole("link", { name: "Connect" })).toHaveCount(0);

  // ---- a computer where someone is asked: the picture, then the mouse and the keyboard
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const remote = await page.context().newPage();
  watch(remote);
  await remote.goto(await row("Front desk PC").getByRole("link", { name: "Connect" }).getAttribute("href") ?? "");
  await expect(remote.getByRole("heading", { name: "Front desk PC", level: 1 })).toBeVisible();
  await expect(remote.getByText("From this browser. Someone at that computer is asked first.")).toBeVisible();
  await settle(remote, ownerSecret, remote.getByText("Encrypted · Not yet verified"));
  let screen = await picture(remote, "Front desk PC");
  await expect(remote.getByRole("region", { name: "The computer's screen" }).getByText(/^(Direct|Through the relay)$/)).toBeVisible();
  await wentOver(remote);
  await expect.poll(async () => (await liveSessions(page)).map((s) => s.route)).toEqual([expect.stringMatching(/^(direct|relay)$/)]);
  await remote.getByTitle("Is this the right computer?").click();
  await expect(remote.locator(".verify-code")).toHaveText(/^[A-Z2-7]{4}(-[A-Z2-7]{4}){4}$/);
  await remote.getByRole("dialog", { name: "Is this the right computer?" }).getByRole("button", { name: "Not now" }).click();
  expect((await liveSessions(page)).map((s) => [s.controller_platform, s.granted_capabilities, s.unattended]))
    .toEqual([["browser", ["view", "control", "clipboard"], false]]);

  // A click in the middle of the picture arrives as the middle of that screen.
  const box = (await screen.boundingBox())!;
  await remote.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await expect(remote.getByText("Your keyboard is on that computer")).toBeVisible();
  await expect.poll(() => inputOf("asked").some((l) => l.includes('"t":"button"') && l.includes('"down":false'))).toBe(true);
  const press = JSON.parse(inputOf("asked").find((l) => l.includes('"t":"button"') && l.includes('"down":true'))!) as { button: string; x: number; y: number };
  expect(press.button).toBe("left");
  // The picture keeps its shape inside the page, so the middle is the middle on both axes.
  expect(Math.abs(press.x - 0.5)).toBeLessThan(0.02);
  expect(Math.abs(press.y - 0.5)).toBeLessThan(0.02);
  // A word typed here is typed there, key by key, in order.
  await remote.keyboard.type("hi", { delay: 40 });
  await remote.mouse.wheel(0, 120);
  await expect.poll(() => inputOf("asked").some((l) => l.includes('"t":"scroll"'))).toBe(true);
  const keys = inputOf("asked").filter((l) => l.includes('"t":"key"')).map((l) => JSON.parse(l) as { code: string; down: boolean }).map((k) => `${k.code}${k.down ? "+" : "-"}`);
  expect(keys).toEqual(["KeyH+", "KeyH-", "KeyI+", "KeyI-"]);
  const scroll = JSON.parse(inputOf("asked").find((l) => l.includes('"t":"scroll"'))!) as { dx: number; dy: number };
  expect(scroll.dx).toBe(0);
  expect(scroll.dy).toBeLessThan(0);

  // Control, Alt and Shift together give the keyboard back, and every key is let go there.
  const releases = () => inputOf("asked").filter((l) => l.includes('"release_all"')).length;
  const releasedBefore = releases();
  await remote.keyboard.down("Control");
  await remote.keyboard.down("Alt");
  await remote.keyboard.down("Shift");
  await remote.keyboard.up("Shift");
  await remote.keyboard.up("Alt");
  await remote.keyboard.up("Control");
  await expect(remote.getByText("Your keyboard is on that computer")).toHaveCount(0);
  await expect.poll(releases).toBeGreaterThan(releasedBefore);
  await remote.keyboard.type("x");
  await remote.waitForTimeout(500);
  expect(inputOf("asked").some((l) => l.includes('"KeyX"'))).toBe(false);

  // Keys the browser keeps for itself are sent from the toolbar: down in order, up in reverse.
  const keysBefore = inputOf("asked").length;
  await remote.getByLabel("Send keys").selectOption("Alt+Tab");
  await expect.poll(() => inputOf("asked").slice(keysBefore).filter((l) => l.includes('"t":"key"')).length).toBe(4);
  expect(inputOf("asked").slice(keysBefore).filter((l) => l.includes('"t":"key"')).map((l) => JSON.parse(l) as { code: string; down: boolean }).map((k) => `${k.code}${k.down ? "+" : "-"}`))
    .toEqual(["AltLeft+", "Tab+", "Tab-", "AltLeft-"]);

  // The clipboard goes each way only when asked for.
  await remote.getByLabel("Clipboard").selectOption("Get its text");
  await expect(remote.getByText("The text from that computer's clipboard is ready.")).toBeVisible();
  await remote.getByRole("button", { name: "Copy that text here" }).click();
  await expect.poll(() => remote.evaluate(() => navigator.clipboard.readText())).toBe("from the front desk");
  await remote.getByLabel("Clipboard").selectOption("Send text to it");
  const send = remote.getByRole("dialog", { name: "Send text to that computer" });
  // The box starts with what is on this computer's clipboard; typing before that has arrived
  // would put both texts in it.
  await expect(send.getByLabel("Text")).toHaveValue("from the front desk");
  await send.getByLabel("Text").fill("from the browser, ünïcode too");
  // A host answers two clipboard requests a second at most, and a script is quicker than a person.
  await remote.waitForTimeout(700);
  await send.getByRole("button", { name: "Send text" }).click();
  await expect(remote.getByRole("status").getByText("The text is on that computer's clipboard. Paste it there.")).toBeVisible();
  await expect.poll(() => clipboardOf("asked")).toBe("from the browser, ünïcode too");

  // Closing the tab ends the session, and every key is let go on that computer.
  const beforeClose = releases();
  await remote.close();
  await expect.poll(async () => (await liveSessions(page)).length, { timeout: 30_000 }).toBe(0);
  await expect.poll(releases).toBeGreaterThan(beforeClose);

  // ---- the main case: a computer nobody is sitting at
  await page.reload();
  const den1 = await openScreen(page, row("Den PC").getByRole("link", { name: "Connect" }));
  await expect(den1.getByRole("heading", { name: "Den PC", level: 1 })).toBeVisible();
  await expect(den1.getByText("From this browser. Nobody at that computer is asked.")).toBeVisible();
  await settle(den1, ownerSecret, den1.getByText(/^Encrypted · /));
  screen = await picture(den1, "Den PC");
  const den = (await screen.boundingBox())!;
  await den1.mouse.click(den.x + den.width / 4, den.y + den.height / 4);
  await den1.keyboard.press("Enter");
  await expect.poll(() => inputOf("den").some((l) => l.includes('"code":"Enter"') && l.includes('"down":false'))).toBe(true);
  expect((await liveSessions(page)).map((s) => [s.controller_platform, s.granted_capabilities, s.unattended]))
    .toEqual([["browser", ["view", "control", "clipboard", "files", "browse"], true]]);

  await shot(den1, "14-control");

  // ---- its files: look, fetch one, send one to a chosen folder
  await den1.getByRole("button", { name: "Get files" }).click();
  const files = den1.getByRole("region", { name: "Files" });
  await files.getByRole("button", { name: "Home", exact: true }).click();
  await files.getByRole("button", { name: "den-disk" }).click();
  await files.getByRole("button", { name: "A folder", exact: true }).click();
  await expect(files.getByRole("row").filter({ hasText: "photo.bin" })).toContainText("5.0 MB");
  // What only root may read is seen as a link to it at most, and is no file to fetch.
  await expect(files.getByRole("row").filter({ hasText: "not yours" })).toBeVisible();
  const folder = join(work, "den-disk", "A folder");
  const digest = (data: Buffer) => createHash("sha256").update(data).digest("hex");
  const coming = den1.waitForEvent("download");
  await files.getByRole("button", { name: "Download photo.bin" }).click();
  const got = await coming;
  expect(got.suggestedFilename()).toBe("photo.bin");
  expect(digest(readFileSync(await got.path()))).toBe(digest(readFileSync(join(folder, "photo.bin"))));
  await expect(files.getByText("Saved by this browser")).toBeVisible();
  const sent = randomBytes(3_000_000);
  await files.locator("input[type=file]:not([data-folder])").setInputFiles([{ name: "note 1.txt", mimeType: "text/plain", buffer: Buffer.from("from the browser") }, { name: "sent.bin", mimeType: "", buffer: sent }]);
  await expect(files.getByText("On that computer", { exact: true })).toHaveCount(2, { timeout: 20_000 });
  expect(digest(readFileSync(join(folder, "sent.bin")))).toBe(digest(sent));
  // Nothing is replaced: the same name gets a number.
  expect(readFileSync(join(folder, "note 1.txt"), "utf8")).toBe("hello\n");
  expect(readFileSync(join(folder, "note 1 (2).txt"), "utf8")).toBe("from the browser");
  await expect(files.getByRole("row").filter({ hasText: "sent.bin" })).toBeVisible();
  await shot(den1, "21-files");
  // A whole folder, picked: it becomes a new one, with what is in it.
  const mine = join(mkdtempSync(join(tmpdir(), "remvanta-")), "Holiday");
  mkdirSync(join(mine, "Day 1"), { recursive: true });
  writeFileSync(join(mine, "list.txt"), "a list");
  writeFileSync(join(mine, "Day 1", "beach.jpg"), sent);
  await files.locator("input[data-folder]").setInputFiles(mine);
  await expect(files.getByText("All 2 files are there")).toBeVisible({ timeout: 20_000 });
  expect(digest(readFileSync(join(folder, "Holiday", "Day 1", "beach.jpg")))).toBe(digest(sent));
  expect(readFileSync(join(folder, "Holiday", "list.txt"), "utf8")).toBe("a list");
  await files.getByRole("button", { name: "Up one folder" }).click();
  await expect(files.getByRole("button", { name: "A folder", exact: true })).toBeVisible();
  await files.getByRole("button", { name: "Close files" }).click();
  await expect.poll(async () => ((await (await page.request.get("/api/v1/audit?event=session.file")).json()) as { items: unknown[] }).items.length).toBe(5);
  // Dropped on the screen while no folder is open: it goes to the Desktop, or home where there is none, and the window stays.
  await drop(den1, "dropped here.txt", "from a drag");
  await expect(den1.getByRole("group", { name: "Transfers" }).getByText("dropped here.txt")).toBeVisible();
  await expect(den1.getByRole("group", { name: "Transfers" }).getByText("On that computer", { exact: true }).last()).toBeVisible({ timeout: 20_000 });
  await shot(den1, "23-dropped");

  // ---- its sound: off until asked for, then a new session brings it. The computer plays a tone of 440 Hz.
  expect(await den1.locator("video").evaluate((v: HTMLVideoElement) => [v.muted, (v.srcObject as MediaStream).getAudioTracks().length])).toEqual([true, 0]);
  await den1.getByRole("button", { name: "Sound", pressed: false }).click();
  await expect(den1.getByRole("button", { name: "Sound", pressed: true })).toBeVisible({ timeout: 60_000 });
  await picture(den1, "Den PC");
  await expect.poll(() => den1.locator("video").evaluate(async (v: HTMLVideoElement) => {
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    analyser.fftSize = 8192;
    context.createMediaStreamSource(v.srcObject as MediaStream).connect(analyser);
    await new Promise((r) => setTimeout(r, 700));
    const levels = new Float32Array(analyser.frequencyBinCount);
    analyser.getFloatFrequencyData(levels);
    const loudest = levels.indexOf(Math.max(...levels));
    const hertz = (loudest * context.sampleRate) / analyser.fftSize;
    await context.close();
    return v.muted || levels[loudest]! < -60 ? 0 : Math.round(hertz / 20) * 20;
  }), { timeout: 30_000 }).toBe(440);
  await den1.getByRole("button", { name: "Sound", pressed: true }).click();
  expect(await den1.locator("video").evaluate((v: HTMLVideoElement) => v.muted)).toBe(true);
  // ---- full screen: the whole panel, so that the way out and the way to stop stay in sight
  const panel = den1.getByRole("region", { name: "The computer's screen" });
  await panel.getByRole("button", { name: "Full screen", exact: true }).click();
  await expect(panel.getByRole("button", { name: "Leave full screen" })).toBeVisible();
  expect(await den1.evaluate(() => document.fullscreenElement?.classList.contains("screen-panel"))).toBe(true);
  await expect(panel.getByRole("button", { name: "Disconnect" })).toBeVisible();
  await expect(panel.getByLabel("Send keys")).toBeVisible();
  await panel.getByRole("button", { name: "Leave full screen" }).click();
  await expect.poll(() => den1.evaluate(() => document.fullscreenElement)).toBeNull();
  await expect(panel.getByRole("button", { name: "Full screen", exact: true })).toBeVisible();

  // The session list and the audit log both say that nobody answered.
  const list = await page.context().newPage();
  watch(list);
  await list.goto("/sessions");
  await expect(list.getByRole("row").filter({ hasText: "Den PC" }).first().getByText("Unattended")).toBeVisible();
  const audit = (await (await list.request.get("/api/v1/audit?event=session.unattended")).json()) as { items: unknown[] };
  expect(audit.items.length).toBe(2); // the second one brought the sound
  await list.close();

  // ---- a second computer beside it, in a window of its own: both go on
  const beside = await openScreen(page, row("Old laptop").getByRole("link", { name: "Watch" }));
  await settle(beside, ownerSecret, beside.getByText(/^Encrypted · /));
  await picture(beside, "Old laptop");
  await expect.poll(async () => (await liveSessions(page)).length).toBe(2);
  await picture(den1, "Den PC");
  // Connect again only brings its window back: the session in it is still the same.
  const before = await page.request.get("/api/v1/sessions?state=CONNECTED").then((a) => a.text());
  await row("Old laptop").getByRole("link", { name: "Watch" }).click();
  await page.waitForTimeout(1500);
  expect(await page.request.get("/api/v1/sessions?state=CONNECTED").then((a) => a.text())).toBe(before);
  expect(page.context().pages().length).toBe(3);
  await beside.getByRole("button", { name: "Disconnect" }).click();
  // The window can be gone before the click is reported as done: that it closes is what counts.
  const closed = beside.waitForEvent("close");
  await beside.getByRole("button", { name: "Close this window" }).click().catch((why: unknown) => { if (!beside.isClosed()) throw why; });
  await closed;
  await expect.poll(async () => (await liveSessions(page)).length).toBe(1);
  await expect(den1.getByRole("button", { name: "Disconnect" })).toBeVisible();

  const denAt = new URL(den1.url()).pathname;
  await den1.getByRole("button", { name: "Disconnect" }).click();
  await expect(den1.getByRole("heading", { name: "You disconnected" })).toBeVisible();
  await den1.close();
  await expect.poll(async () => (await liveSessions(page)).length).toBe(0);

  // ---- with sound remembered, a page nobody has clicked in shows the picture at once, and the sound joins at a click
  await page.evaluate(() => localStorage.setItem("remvanta.sound", "on"));
  const fresh = await page.context().newPage();
  watch(fresh);
  await fresh.goto(denAt);
  // Playwright counts as a person each time it looks into a page: this one is left alone until it plays.
  await expect.poll(async () => (await liveSessions(page)).length, { timeout: 60_000 }).toBe(1);
  await page.waitForTimeout(5000);
  await expect(fresh.getByText("Click anywhere to hear it")).toBeVisible({ timeout: 60_000 });
  await picture(fresh, "Den PC");
  const playing = () => fresh.locator("video").evaluate((v: HTMLVideoElement) => [v.paused, v.muted, v.currentTime > 0]);
  await expect.poll(playing).toEqual([false, true, true]);
  await fresh.getByRole("heading", { name: "Den PC" }).click();
  await expect.poll(playing).toEqual([false, false, true]);
  await expect(fresh.getByText("Click anywhere to hear it")).toHaveCount(0);
  await fresh.getByRole("button", { name: "Disconnect" }).click();
  await fresh.close();
  await page.evaluate(() => localStorage.setItem("remvanta.sound", "off"));
  await expect.poll(async () => (await liveSessions(page)).length).toBe(0);

  // ---- "Always through the server", the switch on the page of the computer: it holds, or the page says why it does not
  const choice = async (on: boolean) => {
    await page.goto(`/devices/${/[0-9a-f-]{36}/.exec(denAt)![0]}`);
    await page.getByLabel("Always through the server").setChecked(on);
  };
  await choice(true);
  const always = await page.context().newPage();
  watch(always);
  await always.goto(denAt);
  await settle(always, ownerSecret, always.getByText(/^Encrypted · /));
  const saysWhy = always.getByText("Remvanta on that computer is too old for it. This session goes the usual way. Update Remvanta there.");
  const clicks = () => inputOf("den").filter((l) => l.includes('"t":"button"') && l.includes('"down":false')).length;
  const clicksBefore = clicks();
  if (older) {
    screen = await picture(always, "Den PC");
    await expect(saysWhy).toBeVisible();
    await wentOver(always);
  } else {
    screen = always.locator("canvas[role=img]");
    await expect(screen).toBeVisible({ timeout: 30_000 });
    // Long enough for WebRTC, which has a way here.
    await always.waitForTimeout(6000);
    expect(await waysOf(always)).toEqual({ pictures: ["canvas"], labels: ["Through the server (443)"] });
    await expect(saysWhy).toHaveCount(0);
  }
  const middle = (await screen.boundingBox())!;
  await always.mouse.click(middle.x + middle.width / 2, middle.y + middle.height / 2);
  await expect.poll(clicks).toBe(clicksBefore + 1);
  expect((await liveSessions(page)).map((s) => s.route)).toEqual([older ? expect.stringMatching(/^(direct|relay)$/) : "server"]);
  await always.getByRole("button", { name: "Disconnect" }).click();
  await expect(always.getByRole("heading", { name: "You disconnected" })).toBeVisible();
  await always.close();
  await choice(false);
  await expect.poll(async () => (await liveSessions(page)).length).toBe(0);

  // ---- a computer with an old app can be watched, and nothing typed here reaches it
  await page.goto("/devices");
  const oldie = await openScreen(page, row("Old laptop").getByRole("link", { name: "Watch" }));
  await expect(oldie.getByText("View only. Update Remvanta on that computer to control it from a browser.")).toBeVisible();
  await settle(oldie, ownerSecret, oldie.getByText(/^Encrypted · /));
  screen = await picture(oldie, "Old laptop");
  await expect(oldie.getByText("View only", { exact: true })).toBeVisible();
  await expect(oldie.getByLabel("Send keys")).toHaveCount(0);
  await expect(oldie.getByLabel("Clipboard")).toHaveCount(0);
  const old = (await screen.boundingBox())!;
  await oldie.mouse.click(old.x + old.width / 2, old.y + old.height / 2);
  await oldie.keyboard.type("no");
  await oldie.waitForTimeout(1000);
  expect(inputOf("old")).toEqual([]);
  expect((await liveSessions(page)).map((s) => s.granted_capabilities)).toEqual([["view"]]);
  await oldie.getByRole("button", { name: "Disconnect" }).click();
  await expect(oldie.getByRole("heading", { name: "You disconnected" })).toBeVisible();
  await oldie.close();

  // ---- a technician: outside the group she sees nothing; inside it she connects the same way
  // The link to this page is hidden while one person uses the server. The page is not.
  await expect(page.getByRole("link", { name: "Users" })).toHaveCount(0);
  await page.goto("/users");
  await page.getByRole("button", { name: "Invite user" }).click();
  let dialog = page.getByRole("dialog", { name: "Invite user" });
  await dialog.getByLabel("Username").fill("aisha");
  await dialog.getByLabel("First name (optional)").fill("Aisha");
  await dialog.getByLabel("Last name (optional)").fill("Rahman");
  await dialog.getByLabel("Role").selectOption({ label: "Technician" });
  await dialog.getByRole("button", { name: "Create invitation link" }).click();
  const link = (await page.getByTestId("invitation-link").textContent())!;
  await page.getByRole("button", { name: "Done" }).click();

  // A fresh browser profile: nothing of the owner's is in it.
  const techContext = await browser.newContext({ baseURL, ignoreHTTPSErrors: Boolean(process.env.REMVANTA_E2E_PROXY_NAME) });
  const tech = await techContext.newPage();
  watch(tech);
  await tech.goto(link);
  await tech.getByLabel("New password", { exact: true }).fill("a-long-technician-password");
  await tech.getByLabel("New password again").fill("a-long-technician-password");
  await tech.getByRole("button", { name: "Set password" }).click();
  await tech.getByRole("button", { name: "Go to sign in" }).click();
  await tech.getByLabel("Username or email").fill("aisha");
  await tech.getByLabel("Password").fill("a-long-technician-password");
  await tech.getByRole("button", { name: "Sign in" }).click();
  await expect(tech.getByRole("heading", { name: "Overview", level: 1 })).toBeVisible();
  await tech.goto("/devices");
  await expect(tech.getByRole("heading", { name: "No devices yet" })).toBeVisible();

  await page.getByRole("link", { name: "Groups" }).click();
  await page.getByRole("button", { name: /^Actions for / }).first().click();
  await page.getByRole("menuitem", { name: "Manage members" }).click();
  dialog = page.getByRole("dialog", { name: /^Members of / });
  await dialog.getByLabel("User to add").selectOption({ label: "Aisha Rahman (Technician)" });
  await dialog.getByRole("button", { name: "Add", exact: true }).click();
  await dialog.getByLabel("Control keyboard and mouse").check();
  await dialog.getByRole("button", { name: "Save members" }).click();
  await expect(page.getByRole("status").getByText("Members saved")).toBeVisible();

  // She turns on two-step sign-in, which connecting with nobody there needs.
  await tech.reload();
  const techRow = (name: string) => tech.getByRole("row").filter({ hasText: name });
  await expect(techRow("Den PC")).toBeVisible();
  await tech.goto("/account");
  await tech.getByRole("button", { name: "Set up two-step sign-in" }).click();
  const techSecret = (await tech.locator(".secret .value").textContent())!;
  await tech.getByLabel("Code from your authenticator app").fill(await freshCode(techSecret));
  await tech.getByRole("button", { name: "Turn on two-step sign-in" }).click();
  await tech.getByLabel("I have saved these codes").check();
  await tech.getByRole("button", { name: "Done" }).click();
  await expect(tech.getByRole("status").getByText("Two-step sign-in is on")).toBeVisible();

  await tech.goto("/devices");
  const hers = await openScreen(tech, techRow("Den PC").getByRole("link", { name: "Connect" }));
  await settle(hers, techSecret, hers.getByText(/^Encrypted · /));
  await picture(hers, "Den PC");
  expect((await liveSessions(page)).map((s) => [s.controller_platform, s.unattended])).toEqual([["browser", true]]);

  // ---- the owner turns the policy's switch off: the open session ends, and the next one asks
  await page.getByRole("link", { name: "Policies" }).click();
  await page.getByRole("button", { name: "Edit" }).first().click();
  dialog = page.getByRole("dialog");
  await dialog.getByLabel("Allow sessions that nobody at the device answers").uncheck();
  await dialog.getByRole("button", { name: "Save changes" }).click();
  // The dialog warns that this may end sessions, and asks once more.
  const again = dialog.getByRole("button", { name: "Save changes" });
  if (await again.isVisible().catch(() => false)) await again.click();
  await settle(page, ownerSecret, page.getByRole("status").getByText(/saved/i));
  await expect(hers.getByRole("heading", { name: "The rules changed" })).toBeVisible({ timeout: 30_000 });
  await hers.getByRole("button", { name: "Connect again" }).click();
  await expect(hers.getByRole("heading", { name: "Waiting for someone at that computer" })).toBeVisible({ timeout: 30_000 });
  await hers.getByRole("button", { name: "Cancel" }).click();
  await techContext.close();

  // ---- a browser that was removed from the account registers itself again
  await page.goto("/account");
  const browsers = page.getByRole("list", { name: "Browsers registered to you" });
  await expect(browsers.getByRole("listitem")).toHaveCount(1);
  await browsers.getByRole("button", { name: /^Remove / }).click();
  await page.getByRole("dialog", { name: "Remove this browser?" }).getByRole("button", { name: "Remove" }).click();
  await expect(browsers.getByRole("listitem")).toHaveCount(0);
  await page.goto("/devices");
  const front = await openScreen(page, row("Front desk PC").getByRole("link", { name: "Connect" }));
  await settle(front, ownerSecret, front.getByText(/^Encrypted · /));
  await picture(front, "Front desk PC");
  await front.getByRole("button", { name: "Disconnect" }).click();
  await expect(front.getByRole("heading", { name: "You disconnected" })).toBeVisible();
  await front.close();
  await page.goto("/account");
  await expect(page.getByRole("list", { name: "Browsers registered to you" }).getByRole("listitem")).toHaveCount(1);

  expect(problems).toEqual([]);
});
