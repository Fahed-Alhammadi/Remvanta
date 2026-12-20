// RDP and VNC from the browser, against real servers: scripts/e2e-gateway.sh starts the
// image, a computer with Remote Desktop (xrdp) and one with VNC (TigerVNC). Each shows one
// terminal that writes down what is typed into it, and the test fetches that as its proof.
// The steps share one server, so they run in order in one test.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { createHmac } from "node:crypto";
import { join } from "node:path";

const env = (name: string) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set: run this test through scripts/e2e-gateway.sh`);
  return value;
};
const password = env("REMVANTA_E2E_PASSWORD");
const rdp = { host: env("REMVANTA_E2E_RDP_HOST"), password: env("REMVANTA_E2E_RDP_PASSWORD"), proof: env("REMVANTA_E2E_RDP_PROOF") };
const vnc = { host: env("REMVANTA_E2E_VNC_HOST"), password: env("REMVANTA_E2E_VNC_PASSWORD"), proof: env("REMVANTA_E2E_VNC_PROOF") };
const shots = process.env.REMVANTA_E2E_SHOTS ?? "";

/** RFC 6238 code for a base32 secret. */
function totp(secret: string): string {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const ch of secret.replace(/=+$/, "")) bits += alphabet.indexOf(ch).toString(2).padStart(5, "0");
  const key = Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000)));
  const mac = createHmac("sha1", key).update(counter).digest();
  const at = mac[mac.length - 1]! & 15;
  return String((mac.readUInt32BE(at) & 0x7fffffff) % 1_000_000).padStart(6, "0");
}

async function shot(page: Page, name: string) {
  if (!shots) return;
  await page.evaluate(() => document.fonts.ready);
  await expect(page.locator(".toast")).toHaveCount(0);
  await page.screenshot({ path: join(shots, name + ".png") });
}

/** What the test computer wrote down, or "" while there is nothing. */
async function proof(base: string, file: string): Promise<string> {
  try {
    const res = await fetch(`${base}/${file}`);
    return res.ok ? await res.text() : "";
  } catch {
    return "";
  }
}

/** True when the remote screen's own canvas holds a picture with more than one colour. */
async function pictureShown(page: Page): Promise<boolean> {
  return page.evaluate(() => {
    const canvas = document.querySelector<HTMLCanvasElement>(".remote-display canvas");
    if (!canvas || canvas.width < 200 || canvas.height < 200) return false;
    const data = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height).data;
    const colours = new Set<number>();
    for (let i = 0; i < data.length; i += 4 * 499) colours.add((data[i]! << 16) | (data[i + 1]! << 8) | data[i + 2]!);
    return colours.size > 1;
  });
}

interface NewComputer { name: string; type: "rdp" | "vnc"; host: string; port?: string; username?: string; password?: string }

/** Adds a computer through the Add device dialog and lands on its page. */
async function addComputer(page: Page, c: NewComputer) {
  await page.goto("/devices");
  await page.getByRole("button", { name: "Add device" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Add device" });
  await dialog.getByRole("radio", { name: "By RDP or VNC" }).check();
  await dialog.getByLabel("Name", { exact: true }).fill(c.name);
  await dialog.getByLabel("Type").selectOption(c.type);
  await dialog.getByLabel("Address").fill(c.host);
  if (c.port) await dialog.getByLabel("Port").fill(c.port);
  if (c.password === undefined) {
    await dialog.getByRole("radio", { name: "Ask each time" }).check();
  } else {
    if (c.username) await dialog.getByLabel(/^User name/).fill(c.username);
    await dialog.getByLabel("Password").fill(c.password);
  }
  await dialog.getByRole("button", { name: "Add computer" }).click();
  await expect(page.getByRole("heading", { name: c.name, level: 1 })).toBeVisible();
}

test("RDP and VNC computers, from the browser", async ({ page, browser }) => {
  const problems: string[] = [];
  const watch = (p: Page) => {
    // A refused request is logged by the browser as a failed load; anything else, such as a
    // picture or style the content rules block, is a problem.
    p.on("console", (m) => { if (m.type() === "error" && !m.text().startsWith("Failed to load resource")) problems.push(m.text()); });
    p.on("pageerror", (e) => problems.push(String(e)));
  };
  watch(page);
  let secret = "";
  /** Connecting needs a recent proof of who is asking. If the server asks again, answer. */
  const connected = async (p: Page) => {
    const confirm = p.getByRole("dialog", { name: "Confirm it is you" });
    const badge = p.getByText("Connected", { exact: true });
    await expect(confirm.or(badge)).toBeVisible({ timeout: 90_000 });
    if (await confirm.isVisible()) {
      await confirm.getByLabel("Code from your authenticator app").fill(totp(secret));
      await confirm.getByRole("button", { name: "Confirm" }).click();
      await expect(badge).toBeVisible({ timeout: 90_000 });
    }
    await expect.poll(() => pictureShown(p), { timeout: 30_000 }).toBe(true);
  };
  /** Clicks the remote screen, which gives it the keyboard, and types one line there. */
  const typeLine = async (p: Page, line: string) => {
    await p.locator(".stage.remote").click({ position: { x: 320, y: 240 } });
    await expect(p.getByText("Your keyboard is on that computer")).toBeVisible();
    await p.keyboard.type(line, { delay: 40 });
    await p.keyboard.press("Enter");
  };

  // ---- first sign-in and two-step setup: without it nobody may connect to such a computer
  await page.goto("/devices");
  await page.getByLabel("Username or email").fill("admin");
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Set up two-step sign-in" })).toBeVisible();
  secret = (await page.locator(".secret .value").textContent())!;
  await page.getByLabel("Code from your authenticator app").fill(totp(secret));
  await page.getByRole("button", { name: "Turn on two-step sign-in" }).click();
  await page.getByLabel("I have saved these codes").check();
  await page.getByRole("button", { name: "Continue to the console" }).click();
  await expect(page.getByRole("heading", { name: "Devices", level: 1 })).toBeVisible();

  // ---- add a computer that is reached by RDP, with its sign-in stored on the server
  await page.getByRole("button", { name: "Add device" }).first().click();
  let dialog = page.getByRole("dialog", { name: "Add device" });
  await dialog.getByRole("radio", { name: "By RDP or VNC" }).check();
  await expect(dialog.getByText("Nothing is installed on that computer.")).toBeVisible();
  await dialog.getByLabel("Name", { exact: true }).fill("Front desk PC");
  await dialog.getByLabel("Address").fill("127.0.0.1");
  await dialog.getByLabel(/^User name/).fill("tester");
  await dialog.getByLabel("Password").fill(rdp.password);
  await shot(page, "13-add-rdp-computer");
  // The server itself is not a computer to connect to.
  await dialog.getByRole("button", { name: "Add computer" }).click();
  await expect(dialog.getByRole("alert").filter({ hasText: "server itself" })).toBeVisible();
  await dialog.getByLabel("Address").fill(rdp.host);
  await dialog.getByRole("button", { name: "Add computer" }).click();
  await expect(page.getByRole("heading", { name: "Front desk PC", level: 1 })).toBeVisible();
  await expect(page.getByText("Stored sealed on your server")).toBeVisible();
  await expect(page.getByText(`${rdp.host}:3389`)).toBeVisible();
  // The password is nowhere on the page.
  expect(await page.content()).not.toContain(rdp.password);
  await shot(page, "14-rdp-computer");
  const rdpPage = page.url();

  // ---- connect: the remote screen appears, and what is typed arrives there
  await page.getByRole("link", { name: "Connect" }).click();
  await connected(page);
  await typeLine(page, "hello42 from the browser");
  await expect.poll(() => proof(rdp.proof, "typed.txt"), { timeout: 20_000 }).toContain("hello42 from the browser");
  await shot(page, "15-rdp-connected");

  // ---- the keyboard can be taken back without the mouse
  await page.keyboard.down("Control");
  await page.keyboard.down("Alt");
  await page.keyboard.down("Shift");
  await page.keyboard.up("Shift");
  await page.keyboard.up("Alt");
  await page.keyboard.up("Control");
  await expect(page.getByText("Your keyboard is on that computer")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Disconnect" })).toBeFocused();

  // ---- text sent from here is on that computer's clipboard
  await page.getByRole("button", { name: "Send text" }).click();
  dialog = page.getByRole("dialog", { name: "Send text to that computer" });
  await dialog.getByLabel("Text").fill("pasted through Remvanta");
  await dialog.getByRole("button", { name: "Send text" }).click();
  await expect(dialog).toHaveCount(0);
  await typeLine(page, "clip");
  await expect.poll(() => proof(rdp.proof, "clip.txt"), { timeout: 20_000 }).toContain("pasted through Remvanta");

  // ---- the session is listed while it runs, and the computer is busy
  const other = await page.context().newPage();
  watch(other);
  await other.goto("/sessions");
  await expect(other.getByRole("row").filter({ hasText: "Front desk PC" }).getByText("Through server")).toBeVisible();
  await other.goto(rdpPage);
  await expect(other.getByText("Someone is connected to it")).toBeVisible();
  await other.close();

  // ---- disconnect
  await page.getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByRole("heading", { name: "You disconnected" })).toBeVisible();
  await page.getByRole("button", { name: "Connect again" }).click();
  await connected(page);
  await page.getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByRole("heading", { name: "You disconnected" })).toBeVisible();

  // ---- a browser without ImageDecoder (an older one, or a page over plain HTTP) still shows the picture
  const older = await browser.newContext({ storageState: await page.context().storageState() });
  await older.addInitScript(() => { delete (window as unknown as { ImageDecoder?: unknown }).ImageDecoder; });
  const olderPage = await older.newPage();
  watch(olderPage);
  await olderPage.goto(rdpPage + "/connect");
  await connected(olderPage);
  expect(await olderPage.evaluate(() => "ImageDecoder" in window)).toBe(false);
  await typeLine(olderPage, "typed without ImageDecoder");
  await expect.poll(() => proof(rdp.proof, "typed.txt"), { timeout: 20_000 }).toContain("typed without ImageDecoder");
  await older.close();
  // Closing the page ended the session: the computer is free again.
  await page.goto(rdpPage);
  await expect(page.getByText("Reached by RDP through this server")).toBeVisible({ timeout: 20_000 });

  // ---- a computer that does not answer says so
  await addComputer(page, { name: "Switched off PC", type: "rdp", host: rdp.host, port: "3390", username: "tester", password: "anything" });
  await page.getByRole("link", { name: "Connect" }).click();
  await expect(page.getByRole("heading", { name: "The computer did not answer" })).toBeVisible({ timeout: 90_000 });

  // ---- VNC, with the sign-in asked each time
  await addComputer(page, { name: "Workshop Linux", type: "vnc", host: vnc.host });
  await expect(page.getByText("Asked at each connection")).toBeVisible();
  await page.getByRole("link", { name: "Connect" }).click();
  let form = page.getByRole("form", { name: "Sign in to that computer" });
  await form.getByLabel("Password").fill("wrong-pw");
  await form.getByRole("button", { name: "Connect" }).click();
  await expect(page.getByRole("heading", { name: "The computer refused the sign-in" })).toBeVisible({ timeout: 90_000 });
  form = page.getByRole("form", { name: "Sign in to that computer" });
  await form.getByLabel("Password").fill(vnc.password);
  await form.getByRole("button", { name: "Connect" }).click();
  await connected(page);
  await typeLine(page, "hello from vnc");
  await expect.poll(() => proof(vnc.proof, "typed.txt"), { timeout: 20_000 }).toContain("hello from vnc");
  await shot(page, "16-vnc-connected");
  await page.getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByRole("heading", { name: "You disconnected" })).toBeVisible();

  // ---- every connection is in the audit log, and no sign-in is
  await page.goto("/audit");
  await expect(page.getByRole("heading", { name: "Audit log", level: 1 })).toBeVisible();
  const audit = await page.content();
  expect(audit).not.toContain(rdp.password);
  expect(audit).not.toContain(vnc.password);

  expect(problems).toEqual([]);
});
