// One journey through the console on a real server: first sign-in, two-step setup, policy,
// group, devices (simulated), an invited user, a live session, the audit log, dark mode, a
// phone-sized window, then settings, a backup, a passkey and a desktop app's sign-in. The steps share one server, so they run in order in one test.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { spawn, spawnSync } from "node:child_process";
import { createHash, createHmac, randomBytes } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const password = process.env.REMVANTA_E2E_PASSWORD!;
const simBinary = process.env.REMVANTA_E2E_SIM!;
const work = process.env.REMVANTA_E2E_WORK!;
const baseURL = process.env.REMVANTA_E2E_URL!;
// The real Remvanta agent, when the script built one. With it the test also watches a device from the browser.
const agent = process.env.REMVANTA_E2E_AGENT ?? "";
const shots = process.env.REMVANTA_SCREENSHOTS ? join(import.meta.dirname, "..", "..", "..", "screenshots", "web") : "";

/** RFC 6238 code for a base32 secret. offset moves forward by whole 30-second steps. */
function totp(secret: string, offset = 0): string {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const ch of secret.replace(/=+$/, "")) bits += alphabet.indexOf(ch).toString(2).padStart(5, "0");
  const key = Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000) + offset));
  const mac = createHmac("sha1", key).update(counter).digest();
  const at = mac[mac.length - 1]! & 15;
  return String((mac.readUInt32BE(at) & 0x7fffffff) % 1_000_000).padStart(6, "0");
}

/** Starts a simulated device with an enrollment code. Returns the folder that holds its state. */
function simulate(name: string, code: string, args: string[], keepRunning = true): string {
  const state = join(work, name.replace(/\W+/g, "-").toLowerCase());
  mkdirSync(state, { recursive: true });
  const all = ["-server", baseURL, "-state", state, "-code", code, "-name", name, ...args];
  if (!keepRunning) {
    const done = spawnSync(simBinary, [...all, "-enroll-only"], { encoding: "utf8" });
    if (done.status !== 0) throw new Error(`simulated device ${name}: ${done.stderr}`);
    return state;
  }
  const child = spawn(simBinary, all, { stdio: "ignore", detached: false });
  writeFileSync(join(state, "pid"), String(child.pid));
  return state;
}

async function shot(page: Page, name: string) {
  if (!shots) return;
  await page.evaluate(() => document.fonts.ready);
  await expect(page.locator(".toast")).toHaveCount(0); // notices fade after four seconds
  await page.screenshot({ path: join(shots, name + ".png") });
}

async function enrollmentCode(page: Page, group: string): Promise<string> {
  await page.getByRole("button", { name: "Add device" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Add device" });
  await dialog.getByLabel("Group").selectOption({ label: group });
  await dialog.getByRole("button", { name: "Show the line" }).click();
  // The line a person pastes into the app: this server's address, a # and the code.
  const line = (await dialog.getByTestId("join-line").textContent())!;
  const [address, code] = line.split("#");
  expect(address).toBe(new URL(page.url()).origin);
  expect(code).toMatch(/^[A-Z2-7]{4}(-[A-Z2-7]{4}){4}$/);
  return code!;
}

test("the console, from first sign-in to a live session", async ({ page, browser }) => {
  const problems: string[] = [];
  // The journey causes refusals on purpose (a wrong password, a taken name). The browser logs
  // each as a failed request; anything else, such as a blocked script or style, is a problem.
  page.on("console", (m) => { if (m.type() === "error" && !m.text().startsWith("Failed to load resource")) problems.push(m.text()); });
  page.on("pageerror", (e) => problems.push(String(e)));

  // ---- sign in: a wrong password says nothing about which part was wrong
  await page.goto("/devices");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await expect(page.getByText("Home Lab")).toBeVisible();
  await shot(page, "01-sign-in");
  await page.getByLabel("Username or email").fill("admin");
  await page.getByLabel("Password").fill("not-the-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toHaveText("The sign-in details are not correct.");
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();

  // ---- an owner must set up two-step sign-in before anything else
  await expect(page.getByRole("heading", { name: "Set up two-step sign-in" })).toBeVisible();
  await expect(page.getByRole("img", { name: "QR code for your authenticator app" })).toBeVisible();
  const secret = (await page.locator(".secret .value").textContent())!;
  await page.getByLabel("Code from your authenticator app").fill("000000");
  await page.getByRole("button", { name: "Turn on two-step sign-in" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  await page.getByLabel("Code from your authenticator app").fill(totp(secret));
  const setupStep = Math.floor(Date.now() / 30000);
  await page.getByRole("button", { name: "Turn on two-step sign-in" }).click();
  await expect(page.locator(".codes li")).toHaveCount(10);
  await expect(page.getByRole("button", { name: "Continue to the console" })).toBeDisabled();
  await page.getByLabel("I have saved these codes").check();
  await page.getByRole("button", { name: "Continue to the console" }).click();

  // ---- the address asked for before signing in is where we land
  await expect(page.getByRole("heading", { name: "Devices", level: 1 })).toBeVisible();
  await expect(page.getByRole("heading", { name: "No devices yet" })).toBeVisible();

  // ---- a policy and a group
  await page.getByRole("link", { name: "Policies" }).click();
  await expect(page.getByRole("cell", { name: "Standard" })).toBeVisible();
  await page.getByRole("button", { name: "New policy" }).click();
  let dialog = page.getByRole("dialog", { name: "New policy" });
  await dialog.getByLabel("Name").fill("Support");
  await expect(dialog.getByLabel("View screen")).toBeDisabled();
  await dialog.getByLabel("Control keyboard and mouse").check();
  await dialog.getByLabel("Clipboard text").check();
  await dialog.getByLabel("Longest session, in minutes").fill("900");
  await expect(dialog.getByRole("button", { name: "Create policy" })).toBeDisabled();
  await dialog.getByLabel("Longest session, in minutes").fill("120");
  await shot(page, "07-policy");
  await dialog.getByRole("button", { name: "Create policy" }).click();
  await expect(page.getByRole("status").getByText("Policy created")).toBeVisible();

  await page.getByRole("link", { name: "Groups" }).click();
  await page.getByRole("button", { name: "New group" }).click();
  dialog = page.getByRole("dialog", { name: "New group" });
  await dialog.getByLabel("Name").fill("Workstations");
  await dialog.getByLabel("Description (optional)").fill("Desks in the office");
  await dialog.getByLabel("Policy").selectOption({ label: "Support" });
  await dialog.getByRole("button", { name: "Create group" }).click();
  await expect(page.getByRole("row").filter({ hasText: "Desks in the office" })).toBeVisible();
  // The same name again is refused, and the form keeps what was typed.
  await page.getByRole("button", { name: "New group" }).click();
  dialog = page.getByRole("dialog", { name: "New group" });
  await dialog.getByLabel("Name").fill("workstations");
  await dialog.getByRole("button", { name: "Create group" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("A group with that name already exists.");
  await expect(dialog.getByLabel("Name")).toHaveValue("workstations");
  await dialog.getByRole("button", { name: "Cancel" }).click();

  // ---- devices: each code is shown once and enrolls one simulated computer
  await page.getByRole("link", { name: "Devices" }).click();
  const devices: [string, string, string[], boolean][] = [
    ["Office PC", "Workstations", ["-platform", "windows", "-os", "11", "-approve"], true],
    ["Mac mini", "Workstations", ["-platform", "macos", "-os", "27.2"], true],
    ["Ubuntu Lab", "Workstations", ["-platform", "linux", "-os", "26.04", "-screen", "denied"], true],
    ["Studio Laptop", "Workstations", ["-platform", "windows", "-os", "11"], false],
    ["Admin MacBook", "Devices", ["-platform", "macos", "-os", "27.2"], true],
  ];
  const states: Record<string, string> = {};
  for (const [name, group, args, keep] of devices) {
    const code = await enrollmentCode(page, group);
    if (name === "Office PC") await shot(page, "04-add-device");
    states[name] = simulate(name, code, args, keep);
    // The window closes by itself once the computer is there.
    await expect(page.getByRole("dialog", { name: "Add device" })).toBeHidden({ timeout: 15_000 });
    await expect(page.getByText(`${name} was added`)).toBeVisible();
  }
  await page.getByLabel("Group").selectOption({ label: "Workstations" });
  const row = (name: string) => page.getByRole("row").filter({ hasText: name });
  await expect(row("Office PC").getByText("Online")).toBeVisible();
  await expect(row("Mac mini").getByText("Online")).toBeVisible();
  await expect(row("Ubuntu Lab").getByText("Needs permission")).toBeVisible();
  await expect(row("Studio Laptop").getByText("Offline")).toBeVisible();
  await expect(page.getByRole("row")).toHaveCount(5);
  await expect(page).toHaveURL(/group=/);
  await page.getByLabel("Status").selectOption({ label: "Needs permission" });
  await expect(page.getByRole("row")).toHaveCount(2);
  await page.getByLabel("Search device name").fill("no such computer");
  await expect(page.getByRole("heading", { name: "No matching devices" })).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(page.getByRole("row")).toHaveCount(6);

  // ---- one device: its facts, and a rename
  await row("Mac mini").getByRole("link", { name: "Mac mini" }).click();
  await expect(page.getByRole("heading", { name: "Mac mini", level: 1 })).toBeVisible();
  await expect(page.getByText("In software on the computer")).toBeVisible();
  await page.getByRole("button", { name: "Edit" }).click();
  dialog = page.getByRole("dialog", { name: "Edit device" });
  await dialog.getByLabel("Name").fill("Mac mini M4");
  await dialog.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByRole("heading", { name: "Mac mini M4", level: 1 })).toBeVisible();

  // ---- a technician is invited, chooses a password, and sees only their part
  await page.getByRole("link", { name: "Users" }).click();
  await page.getByRole("button", { name: "Invite user" }).click();
  dialog = page.getByRole("dialog", { name: "Invite user" });
  await dialog.getByLabel("Username").fill("aisha");
  await dialog.getByLabel("Display name (optional)").fill("Aisha Rahman");
  await dialog.getByLabel("Role").selectOption({ label: "Technician" });
  await dialog.getByRole("button", { name: "Invite user" }).click();
  const link = (await page.getByTestId("invitation-link").textContent())!;
  expect(link).toContain("/invite#");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("row").filter({ hasText: "Aisha Rahman" }).getByText("Invited")).toBeVisible();

  const techContext = await browser.newContext({ baseURL });
  const tech = await techContext.newPage();
  await tech.goto(link);
  await tech.getByLabel("New password", { exact: true }).fill("a-long-technician-password");
  await tech.getByLabel("New password again").fill("a-long-technician-password");
  await tech.getByRole("button", { name: "Set password" }).click();
  await expect(tech.getByRole("heading", { name: "Your account is ready" })).toBeVisible();
  expect(tech.url()).not.toContain("#");
  await tech.getByRole("button", { name: "Go to sign in" }).click();
  await tech.getByLabel("Username or email").fill("aisha");
  await tech.getByLabel("Password").fill("a-long-technician-password");
  await tech.getByRole("button", { name: "Sign in" }).click();
  await expect(tech.getByRole("heading", { name: "Overview", level: 1 })).toBeVisible();
  await expect(tech.getByRole("navigation", { name: "Main" }).getByRole("link")).toHaveText(["Overview", "Devices", "Sessions"]);
  await tech.goto("/users");
  await expect(tech.getByRole("heading", { name: "You do not have access" })).toBeVisible();
  await tech.goto("/devices");
  await expect(tech.getByRole("heading", { name: "No devices yet" })).toBeVisible();

  // The owner adds her to the group with view and control.
  await page.getByRole("link", { name: "Groups" }).click();
  await page.getByRole("button", { name: "Actions for Workstations" }).click();
  await page.getByRole("menuitem", { name: "Manage members" }).click();
  dialog = page.getByRole("dialog", { name: "Members of Workstations" });
  await dialog.getByLabel("User to add").selectOption({ label: "Aisha Rahman (Technician)" });
  await dialog.getByRole("button", { name: "Add", exact: true }).click();
  await dialog.getByLabel("Control keyboard and mouse").check();
  await dialog.getByRole("button", { name: "Save members" }).click();
  await expect(page.getByRole("status").getByText("Members saved")).toBeVisible();
  await tech.reload();
  await expect(tech.getByRole("row")).toHaveCount(5);

  // ---- a session: asked for by the technician from an enrolled app, approved by the host
  const csrf = ((await (await tech.request.get("/api/v1/me")).json()) as { csrf_token: string }).csrf_token;
  const officeId = readFileSync(join(states["Office PC"]!, "device.id"), "utf8").trim();
  const controllerToken = readFileSync(join(states["Admin MacBook"]!, "token"), "utf8").trim();
  const asked = await tech.request.post("/api/v1/sessions", {
    headers: { Authorization: `Bearer ${controllerToken}`, "X-CSRF-Token": csrf },
    data: { device_id: officeId, capabilities: ["view", "control", "files"] },
  });
  expect(asked.status()).toBe(201);

  await page.getByRole("link", { name: "Sessions" }).click();
  const session = page.getByRole("row").filter({ hasText: "Office PC" });
  await expect(session.getByText("Connected", { exact: true })).toBeVisible();
  await expect(session.getByText("Direct")).toBeVisible();
  await expect(session.getByText("Aisha Rahman")).toBeVisible();
  await shot(page, "06-sessions");
  await session.getByRole("button", { name: "Office PC" }).click();
  dialog = page.getByRole("dialog", { name: "Session details" });
  // Files were asked for, but the policy does not allow them, so they were never offered.
  await expect(dialog.locator("dd").filter({ hasText: "File transfer" })).toHaveCount(1);
  await expect(dialog.getByText("Admin MacBook")).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).first().click();

  await page.getByRole("link", { name: "Overview" }).click();
  await expect(page.getByRole("link", { name: /Active sessions/ })).toContainText("1");
  await expect(page.getByRole("link", { name: /Needs attention/ })).toContainText("1");
  await expect(page.getByRole("link", { name: /Online/ })).toContainText("1 more is in a session");
  await expect(page.getByRole("heading", { name: "Server health" })).toBeVisible();
  await shot(page, "02-overview");
  await page.getByRole("link", { name: /Needs attention/ }).click();
  await expect(page).toHaveURL(/status=NEEDS_PERMISSION/);
  await expect(page.getByRole("row")).toHaveCount(2);
  await page.getByLabel("Status").selectOption({ label: "All statuses" });
  await expect(row("Office PC").getByText("Busy")).toBeVisible();
  await shot(page, "03-devices");
  await row("Office PC").getByRole("link", { name: "Office PC" }).click();
  await expect(page.getByRole("heading", { name: "Recent sessions" })).toBeVisible();
  await shot(page, "05-device");

  // The technician sees her own session and may end it; the owner ends it here.
  await tech.goto("/sessions");
  await expect(tech.getByRole("row").filter({ hasText: "Office PC" }).getByRole("button", { name: "End" })).toBeVisible();
  await page.getByRole("link", { name: "Sessions" }).click();
  await session.getByRole("button", { name: "End" }).click();
  dialog = page.getByRole("dialog", { name: "End session" });
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await dialog.getByRole("button", { name: "End session" }).click();
  await expect(page.getByRole("heading", { name: "No active sessions" })).toBeVisible();
  await page.getByRole("tab", { name: "History" }).click();
  await expect(page.getByRole("row").filter({ hasText: "Office PC" }).getByText("Revoked")).toBeVisible();
  await expect(tech.getByRole("heading", { name: "No active sessions" })).toBeVisible();

  // ---- the audit log tells the story and exports it
  await page.getByRole("link", { name: "Audit log" }).click();
  await expect(page.getByRole("row").filter({ hasText: "Session revoked" })).toBeVisible();
  await page.getByLabel("Event").selectOption({ label: "Session requested" });
  await expect(page.getByRole("row")).toHaveCount(2);
  await page.getByRole("button", { name: "Session requested" }).click();
  await expect(page.getByRole("dialog").getByText("session.requested")).toBeVisible();
  await page.getByRole("dialog").getByRole("button", { name: "Close" }).first().click();
  await page.getByLabel("Event").selectOption({ label: "All events" });
  await shot(page, "08-audit");
  const download = page.waitForEvent("download");
  await page.getByRole("link", { name: "Export CSV" }).click();
  const csv = readFileSync(await (await download).path(), "utf8");
  expect(csv.split("\n")[0]).toContain("time,event,outcome,actor,device,session_id");
  expect(csv).toContain("session.requested");
  expect(csv).not.toContain(password);

  // ---- revoking a device asks first, names it, and removes it
  await page.getByRole("link", { name: "Devices" }).click();
  await row("Studio Laptop").getByRole("link", { name: "Details" }).click();
  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Revoke device" }).click();
  dialog = page.getByRole("dialog", { name: "Revoke device" });
  await expect(dialog).toContainText("Studio Laptop");
  await dialog.getByRole("button", { name: "Revoke device" }).click();
  await expect(page).toHaveURL(/\/devices$/);
  await expect(row("Studio Laptop")).toHaveCount(0);

  // ---- appearance: dark, kept across a reload; then a phone-sized window
  await page.getByRole("link", { name: /admin/ }).click();
  await page.getByRole("radio", { name: "Dark" }).check();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("link", { name: "Devices" }).click();
  await expect(row("Office PC").getByText("Online")).toBeVisible();
  await shot(page, "09-devices-dark");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("navigation", { name: "Main" })).toBeHidden();
  await expect(row("Office PC").getByText("Online")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await shot(page, "10-phone-dark");
  await page.getByRole("button", { name: "Open menu" }).click();
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Overview" }).click();
  await expect(page.getByRole("heading", { name: "Overview", level: 1 })).toBeVisible();
  await page.setViewportSize({ width: 1440, height: 900 });

  // ---- sign out, and back in with a code. A code is good once, so wait for the next one.
  await page.getByRole("link", { name: /admin/ }).click();
  await page.getByRole("radio", { name: "Light" }).check();
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await page.goto("/audit");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await page.getByLabel("Username or email").fill("admin");
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Verify your identity" })).toBeVisible();
  while (Math.floor(Date.now() / 30000) <= setupStep) await page.waitForTimeout(500);
  await page.getByLabel("Code from your authenticator app").fill(totp(secret));
  await page.getByRole("button", { name: "Verify" }).click();
  await expect(page.getByRole("heading", { name: "Audit log", level: 1 })).toBeVisible();

  // ---- settings are edited in the console and checked by the server
  await page.getByRole("link", { name: "Settings" }).click();
  const relaySection = page.getByRole("region", { name: "Relay" });
  // The relay runs inside the image. Without the image there is none, and the console must say so.
  await expect(relaySection.getByText(process.env.REMVANTA_E2E_IMAGE ? "Working" : "Not reachable")).toBeVisible();
  await expect(relaySection.getByRole("button", { name: "Save" })).toBeDisabled();
  await relaySection.getByLabel("Relay address").fill("not/a/host");
  await relaySection.getByRole("button", { name: "Save" }).click();
  await expect(relaySection.getByRole("alert")).toBeVisible();
  await relaySection.getByRole("button", { name: "Discard changes" }).click();
  const history = page.getByRole("region", { name: "History" });
  await history.getByRole("group", { name: "Ended sessions" }).getByLabel("Keep for ever").check();
  await history.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").getByText("History saved")).toBeVisible();
  const general = page.getByRole("region", { name: "General" });
  await general.getByLabel("Organization name").fill("Home Lab 2");
  await general.getByRole("button", { name: "Save" }).click();
  await expect(page.locator(".topbar")).toContainText("Home Lab 2");
  await general.getByLabel("Organization name").fill("Home Lab");
  await general.getByRole("button", { name: "Save" }).click();
  await expect(page.locator(".topbar")).not.toContainText("Home Lab 2");

  // ---- a backup made by hand appears in the list
  const backups = page.getByRole("region", { name: "Backups" });
  await backups.getByRole("button", { name: "Back up now" }).click();
  await expect(backups.getByRole("row").filter({ hasText: "By hand" })).toHaveCount(1);
  await expect(backups.getByRole("row").filter({ hasText: /remvanta-manual-\d{8}-\d{6}\.tar/ })).toBeVisible();
  await shot(page, "11-settings");

  // ---- a passkey, kept by a virtual authenticator that stands in for Touch ID or a phone
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  await page.getByRole("link", { name: /admin/ }).click();
  const passkeys = page.getByRole("region", { name: "Passkeys" });
  await passkeys.getByRole("button", { name: "Add a passkey" }).click();
  dialog = page.getByRole("dialog", { name: "Add a passkey" });
  await dialog.getByLabel("Name for this passkey").fill("Test key");
  await dialog.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("status").getByText("Passkey added")).toBeVisible();
  await expect(passkeys.getByRole("listitem").filter({ hasText: "Test key" })).toContainText("Not used yet.");

  // ---- a risky change after the proof of identity has gone stale asks for a code first.
  // The shortest time that can be set is a minute, so the test waits a minute.
  await page.getByRole("link", { name: "Settings" }).click();
  const security = page.getByRole("region", { name: "Sign-in and sessions" });
  await security.getByLabel("Ask again before a risky change after").fill("1");
  await security.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").getByText("Sign-in and sessions saved")).toBeVisible();

  // ---- a desktop app signs in through the browser (authorization code with PKCE). The
  // test plays the app: it listens on this computer and trades the code for tokens.
  const verifier = randomBytes(40).toString("base64url");
  const challenge = createHash("sha256").update(verifier).digest("base64url");
  let callback: URL | undefined;
  const app = createServer((req, res) => {
    if (req.url?.startsWith("/callback")) callback = new URL(req.url, "http://127.0.0.1");
    res.writeHead(200, { "Content-Type": "text/html" }).end("<!doctype html><title>Signed in</title><h1>You can close this tab</h1>");
  });
  await new Promise<void>((resolve) => app.listen(0, "127.0.0.1", resolve));
  const redirect = `http://127.0.0.1:${(app.address() as AddressInfo).port}/callback`;
  const ask = new URLSearchParams({ client_id: "remvanta-desktop", redirect_uri: redirect, code_challenge: challenge, code_challenge_method: "S256", state: "state-123", app_name: "Test Mac" });
  await page.waitForTimeout(62_000);
  await page.goto("/authorize?" + ask.toString());
  await expect(page.getByRole("heading", { name: "Sign in to the Remvanta app?" })).toBeVisible();
  await expect(page.getByRole("main")).toContainText("Test Mac");
  await shot(page, "12-app-sign-in");
  await page.getByRole("button", { name: "Allow" }).click();
  dialog = page.getByRole("dialog", { name: "Confirm it is you" });
  await dialog.getByLabel("Code from your authenticator app").fill("000000");
  await dialog.getByRole("button", { name: "Confirm" }).click();
  await expect(dialog.getByRole("alert")).toBeVisible();
  await dialog.getByLabel("Code from your authenticator app").fill(totp(secret));
  await dialog.getByRole("button", { name: "Confirm" }).click();
  await expect(page.getByRole("heading", { name: "You can close this tab" })).toBeVisible();
  expect(callback?.searchParams.get("state")).toBe("state-123");
  const exchange = (body: object) => fetch(baseURL + "/api/v1/apps/token", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  const firstCode = callback!.searchParams.get("code")!;
  expect((await exchange({ grant_type: "authorization_code", client_id: "remvanta-desktop", code: firstCode, code_verifier: "x".repeat(50), redirect_uri: redirect })).status).toBe(400);
  // The wrong guess spent the code: the right verifier no longer gets anything for it.
  expect((await exchange({ grant_type: "authorization_code", client_id: "remvanta-desktop", code: firstCode, code_verifier: verifier, redirect_uri: redirect })).status).toBe(400);
  callback = undefined;
  await page.goto("/authorize?" + ask.toString().replace("state-123", "state-456"));
  await page.getByRole("button", { name: "Allow" }).click();
  await expect(page.getByRole("heading", { name: "You can close this tab" })).toBeVisible();
  app.close();
  expect(callback!.searchParams.get("state")).toBe("state-456");
  const granted = await exchange({ grant_type: "authorization_code", client_id: "remvanta-desktop", code: callback!.searchParams.get("code"), code_verifier: verifier, redirect_uri: redirect });
  expect(granted.status).toBe(200);
  const tokens = (await granted.json()) as { access_token: string };
  const asApp = () => fetch(baseURL + "/api/v1/me", { headers: { "X-Remvanta-Access-Token": tokens.access_token } });
  expect(((await (await asApp()).json()) as { user: { username: string } }).user.username).toBe("admin");

  // ---- watch a device from this browser (needs the real agent; it sends a drawn picture, not a screen)
  if (agent) {
    await page.goto("/devices");
    const code = await enrollmentCode(page, "Workstations");
    await page.getByRole("dialog", { name: "Add device" }).getByRole("button", { name: "Done" }).click();
    const state = join(work, "pattern-host");
    mkdirSync(state, { recursive: true });
    const run = (...args: string[]) => {
      const done = spawnSync(agent, ["--state", state, ...args], { encoding: "utf8" });
      if (done.status !== 0) throw new Error(`agent ${args[0]}: ${done.stderr}`);
    };
    run("server", baseURL);
    run("enroll", code, "Pattern host");
    const host = spawn(agent, ["--state", state, "host", "--approve", "--test-pattern"], { stdio: "ignore" });
    writeFileSync(join(state, "pid"), String(host.pid));

    await page.getByRole("link", { name: "Pattern host" }).click();
    await page.getByRole("link", { name: "Watch" }).click();
    await expect(page.getByRole("heading", { name: "Watch Pattern host", level: 1 })).toBeVisible();
    // Registering this browser asks for a fresh check, unless one was just given.
    const confirm = page.getByRole("dialog", { name: "Confirm it is you" });
    const label = page.getByText("Encrypted · Not yet verified");
    await expect(confirm.or(label)).toBeVisible({ timeout: 30_000 });
    if (await confirm.isVisible()) {
      await confirm.getByLabel("Code from your authenticator app").fill(totp(secret));
      await confirm.getByRole("button", { name: "Confirm" }).click();
    }
    await expect(label).toBeVisible({ timeout: 30_000 });
    const screen = page.getByLabel("Screen of Pattern host");
    await expect(screen).toBeVisible({ timeout: 30_000 });
    // A real picture arrives and keeps arriving.
    await expect.poll(() => screen.evaluate((v: HTMLVideoElement) => v.videoWidth), { timeout: 30_000 }).toBeGreaterThan(300);
    const before = await screen.evaluate((v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames);
    await expect.poll(() => screen.evaluate((v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames), { timeout: 30_000 }).toBeGreaterThan(before + 5);
    await expect(page.getByRole("region", { name: "The device's screen" }).getByText(/^(Direct|Relay)$/)).toBeVisible();
    await expect(page.locator(".verify-code")).toHaveText(/^[A-Z2-7]{4}(-[A-Z2-7]{4}){4}$/);
    await shot(page, "14-watch");
    await page.getByRole("button", { name: "The codes match" }).click();
    await expect(page.getByText("Encrypted · Verified device")).toBeVisible();

    // The server knows the session as a browser's, view only.
    const live = (await (await page.request.get("/api/v1/sessions?state=CONNECTED")).json()) as { items: { controller_platform: string; granted_capabilities: string[] }[] };
    expect(live.items.map((s) => [s.controller_platform, s.granted_capabilities])).toEqual([["browser", ["view"]]]);

    await page.getByRole("button", { name: "Stop watching" }).click();
    await expect(page.getByRole("heading", { name: "You stopped watching" })).toBeVisible();
    // Asking again reuses the registration, and the verified label is remembered.
    await page.getByRole("button", { name: "Ask again" }).click();
    await expect(page.getByText("Encrypted · Verified device")).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => screen.evaluate((v: HTMLVideoElement) => v.videoWidth), { timeout: 30_000 }).toBeGreaterThan(300);

    // Removing the browser from the account ends the session at once.
    const account = await page.context().newPage();
    await account.goto("/account");
    const browsers = account.getByRole("region", { name: "Browsers that can watch" });
    await expect(browsers.getByRole("listitem")).toHaveCount(1);
    await browsers.getByRole("button", { name: /^Remove / }).click();
    await account.getByRole("dialog", { name: "Remove this browser?" }).getByRole("button", { name: "Remove" }).click();
    await expect(browsers.getByRole("listitem")).toHaveCount(0);
    await account.close();
    await expect(page.getByRole("heading", { name: "Access was removed" })).toBeVisible();
    host.kill();
  }

  // ---- sign out, and back in with the passkey alone
  await page.goto("/account");
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await page.getByRole("button", { name: "Use a passkey" }).click();
  await expect(page.getByRole("heading", { name: "Account", level: 1 })).toBeVisible();
  await expect(page.getByRole("region", { name: "Passkeys" }).getByRole("listitem").filter({ hasText: "Test key" })).toContainText("Last used");
  const apps = page.getByRole("region", { name: "Signed-in apps" });
  await expect(apps.getByRole("listitem")).toContainText("Test Mac");
  await page.getByRole("region", { name: "Passkeys" }).scrollIntoViewIfNeeded();
  await apps.scrollIntoViewIfNeeded();
  await shot(page, "13-account");
  await apps.getByRole("button", { name: "Sign out Test Mac" }).click();
  await page.getByRole("dialog", { name: "Sign this app out?" }).getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("status").getByText("App signed out")).toBeVisible();
  expect((await asApp()).status).toBe(401);
  await page.getByRole("button", { name: "Remove Test key" }).click();
  await page.getByRole("dialog", { name: "Remove this passkey?" }).getByRole("button", { name: "Remove passkey" }).click();
  await expect(page.getByRole("status").getByText("Passkey removed")).toBeVisible();
  await expect(page.getByRole("region", { name: "Passkeys" }).getByRole("listitem")).toHaveCount(0);

  await techContext.close();
  // The strict content policy must not have blocked anything, and nothing may have thrown.
  expect(problems).toEqual([]);
});
