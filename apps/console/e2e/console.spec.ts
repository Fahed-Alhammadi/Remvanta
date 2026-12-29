// One journey through the console on a real server: first sign-in, two-step setup, policy,
// group, devices (simulated), an invited user, a live session, the audit log, dark mode, a
// phone-sized window, then settings, a backup, full control, a passkey, a desktop app's sign-in and an
// owner's way back in. The steps share one server, so they run in order in one test.
// Connecting to a computer from the browser has its own test: control.spec.ts.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { execSync, spawn } from "node:child_process";
import { createHash, createHmac, randomBytes } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const password = process.env.REMVANTA_E2E_PASSWORD!;
const simBinary = process.env.REMVANTA_E2E_SIM!;
const work = process.env.REMVANTA_E2E_WORK!;
const baseURL = process.env.REMVANTA_E2E_URL!;
/** Prints the link for an owner who lost the password. The command runs where the server runs, so the script that started it says how. */
const resetOwner = process.env.REMVANTA_E2E_RESET ?? (process.env.REMVANTA_E2E_IMAGE ? "docker exec remvanta-e2e remvanta reset-owner" : "");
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

/** The version in development: what an up-to-date computer reports. */
const version = readFileSync(join(import.meta.dirname, "..", "..", "..", "core", "Cargo.toml"), "utf8").match(/^version = "(.+)"/m)![1]!;

/** Starts a simulated device. Returns the folder that holds its state. */
function simulate(name: string, args: string[]): string {
  const state = join(work, name.replace(/\W+/g, "-").toLowerCase());
  mkdirSync(state, { recursive: true });
  const all = ["-server", baseURL, "-state", state, "-name", name, "-version", version, ...args];
  const said = openSync(join(state, "log"), "a"); // shown by scripts/e2e-console.sh when the test fails
  const child = spawn(simBinary, all, { stdio: ["ignore", said, said], detached: false });
  writeFileSync(join(state, "pid"), String(child.pid));
  return state;
}

async function shot(page: Page, name: string) {
  if (!shots) return;
  await page.evaluate(() => document.fonts.ready);
  await expect(page.locator(".toast")).toHaveCount(0); // notices fade after four seconds
  await page.screenshot({ path: join(shots, name + ".png") });
}

/** Adds a simulated computer as a person does: it asks, and the console accepts it when both show the same code. */
async function add(page: Page, name: string, group: string, args: string[], picture = ""): Promise<string> {
  await page.getByRole("button", { name: "Add device" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Add device" });
  await expect(dialog.getByTestId("server-address")).toHaveText(new URL(page.url()).origin);
  await expect(dialog.getByText("Waiting for the computer to ask")).toBeVisible();
  const state = simulate(name, ["-ask", ...args]);
  const card = dialog.getByRole("region", { name: `${name} wants to join` });
  await expect(card).toBeVisible({ timeout: 15_000 });
  await expect(card.getByTestId("join-code")).toHaveText(readFileSync(join(state, "code"), "utf8"));
  await card.getByLabel("Group").selectOption({ label: group });
  if (picture) await shot(page, picture);
  await card.getByRole("button", { name: "Accept" }).click();
  // The window closes by itself once the computer is there.
  await expect(dialog).toBeHidden({ timeout: 15_000 });
  await expect(page.getByText(`${name} was added`)).toBeVisible();
  return state;
}

test("the console, from first sign-in to a live session", async ({ page, browser }) => {
  if (!resetOwner) throw new Error("REMVANTA_E2E_RESET is not set: give the command that runs `remvanta reset-owner` against this server");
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

  // ---- one person, one group, one policy that allows everything: the rest is hidden until it is asked for
  const links = page.getByRole("navigation", { name: "Main" }).getByRole("link");
  await expect(links).toHaveText(["Overview", "Devices", "Sessions", "Audit log", "Settings"]);
  await expect(page.getByLabel("Group")).toHaveCount(0);
  await page.getByRole("link", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Show groups and users" }).click();
  await expect(links).toHaveText(["Overview", "Devices", "Groups", "Sessions", "Users", "Policies", "Audit log", "Settings"]);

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

  // ---- devices: each one asks, and is accepted when the codes are the same
  await page.getByRole("link", { name: "Devices" }).click();
  const devices: [string, string, string[], boolean][] = [
    ["Office PC", "Workstations", ["-platform", "windows", "-os", "11", "-approve"], true],
    ["Mac mini", "Workstations", ["-platform", "macos", "-os", "27.2", "-unattended"], true],
    ["Ubuntu Lab", "Workstations", ["-platform", "linux", "-os", "26.04", "-screen", "denied"], true],
    ["Studio Laptop", "Workstations", ["-platform", "windows", "-os", "11"], false],
    ["Admin MacBook", "Devices", ["-platform", "macos", "-os", "27.2", "-unattended"], true],
  ];
  const states: Record<string, string> = {};
  for (const [name, group, args, keep] of devices) {
    states[name] = await add(page, name, group, keep ? args : [...args, "-enroll-only"], name === "Office PC" ? "04-add-device" : "");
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

  // ---- which computers can be reached with nobody there, and what the others lack
  await page.getByRole("link", { name: "See what is missing" }).click();
  await expect(page.getByRole("heading", { name: "Ready to be reached", level: 1 })).toBeVisible();
  await expect(page.getByText("1 of 5 computers can be used from here")).toBeVisible();
  const about = (name: string) => page.getByRole("region", { name });
  await expect(about("Admin MacBook").getByText("Ready", { exact: true })).toBeVisible();
  await expect(about("Admin MacBook").getByText("After a restart someone has to sign in there")).toBeVisible();
  await expect(about("Mac mini").getByRole("listitem")).toHaveCount(1);
  await expect(about("Mac mini").getByText("Its group's policy wants a person there to say yes")).toBeVisible();
  await expect(about("Ubuntu Lab").getByText("Remvanta may not see its screen")).toBeVisible();
  await expect(about("Office PC").getByText("The Remvanta service is not set up")).toBeVisible();
  await expect(about("Office PC").getByText("It lets nobody connect while nobody is there")).toBeVisible();
  await expect(about("Studio Laptop").getByText("It has not connected yet")).toBeVisible();
  await shot(page, "19-ready");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("navigation", { name: "Main" })).toBeHidden(); // the menu slides away
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await shot(page, "20-ready-phone");
  await page.setViewportSize({ width: 1440, height: 900 });
  // It is part of Devices, and the page of one computer says the same.
  await expect(page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Devices" })).toHaveAttribute("aria-current", "page");
  await about("Mac mini").getByRole("link", { name: "Mac mini" }).click();
  await expect(page.getByRole("region", { name: "With nobody there" }).getByText("1 thing to do")).toBeVisible();
  await page.getByRole("link", { name: "Devices", exact: true }).first().click();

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
  await dialog.getByLabel("First name (optional)").fill("Aisha");
  await dialog.getByLabel("Last name (optional)").fill("Rahman");
  await dialog.getByLabel("Role").selectOption({ label: "Technician" });
  await expect(dialog.getByText("You get a private link in the next step.")).toBeVisible();
  await shot(page, "26-invite");
  await dialog.getByRole("button", { name: "Create invitation link" }).click();
  const link = (await page.getByTestId("invitation-link").textContent())!;
  expect(link).toMatch(/\/invite#[\w-]+\/aisha$/);
  await shot(page, "27-invitation-link");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("row").filter({ hasText: "Aisha Rahman" }).getByText("Invited")).toBeVisible();

  // ---- somebody typed wrong: corrected, given a new link, and deleted
  await page.getByRole("button", { name: "Invite user" }).click();
  dialog = page.getByRole("dialog", { name: "Invite user" });
  await dialog.getByLabel("Username").fill("lena");
  await dialog.getByLabel("Email (optional)").fill("lena@example.con");
  await dialog.getByRole("button", { name: "Create invitation link" }).click();
  const gone = (await page.getByTestId("invitation-link").textContent())!;
  await page.getByRole("button", { name: "Done" }).click();
  await page.getByRole("button", { name: "Edit lena" }).click();
  dialog = page.getByRole("dialog", { name: "Edit lena" });
  await dialog.getByLabel("First name").fill("Lena");
  await dialog.getByLabel("Email").fill("lena@example.com");
  await dialog.getByLabel("Role").selectOption({ label: "Viewer" });
  await shot(page, "29-edit-user");
  await dialog.getByRole("button", { name: "Save changes" }).click();
  const lena = page.getByRole("row").filter({ hasText: "lena@example.com" });
  await expect(lena.getByText("Needs a new link")).toBeVisible(); // the old link went to the wrong address
  await expect(lena.getByText("Viewer")).toBeVisible();
  await lena.getByRole("button", { name: "Actions for Lena" }).click();
  // It ends where its button ends, also beside a scroll bar.
  const [button, list] = [(await lena.getByRole("button", { name: "Actions for Lena" }).boundingBox())!, (await page.getByRole("menu").boundingBox())!];
  expect(Math.abs(button.x + button.width - list.x - list.width)).toBeLessThan(1);
  await shot(page, "30-users");
  await page.keyboard.press("Escape");
  const full = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await lena.getByRole("button", { name: "Actions for Lena" }).click();
  await expect(page.getByRole("menuitem", { name: "Delete user" })).toBeInViewport({ ratio: 1 });
  expect((await page.getByRole("menu").boundingBox())!.x).toBeGreaterThanOrEqual(8);
  await page.keyboard.press("Escape");
  await page.setViewportSize(full);
  await lena.getByRole("button", { name: "Actions for Lena" }).click();
  await page.getByRole("menuitem", { name: "New invitation link" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Create link" }).click();
  const fresh = (await page.getByTestId("invitation-link").textContent())!;
  expect(fresh).not.toBe(gone);
  await page.getByRole("button", { name: "Done" }).click();
  await expect(lena.getByText("Invited")).toBeVisible();
  const lenaContext = await browser.newContext({ baseURL });
  const hers = await lenaContext.newPage();
  const choose = async (password: string) => {
    await hers.getByLabel("New password", { exact: true }).fill(password);
    await hers.getByLabel("New password again").fill(password);
    await hers.getByRole("button", { name: "Set password" }).click();
  };
  await hers.goto(gone);
  await choose("a-long-first-password");
  await expect(hers.getByText("This invitation is not valid or has expired.")).toBeVisible();
  await hers.goto("about:blank");
  await hers.goto(fresh);
  await choose("a-long-first-password");
  await expect(hers.getByText("Sign in with the username lena")).toBeVisible();
  // She forgets it: a link for a new one.
  await page.reload();
  await lena.getByRole("button", { name: "Actions for Lena" }).click();
  await page.getByRole("menuitem", { name: "New password link" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Create link" }).click();
  await hers.goto((await page.getByTestId("password-link").textContent())!);
  await page.getByRole("button", { name: "Done" }).click();
  await choose("a-long-second-password");
  await expect(hers.getByRole("heading", { name: "Your password is set" })).toBeVisible();
  await hers.getByRole("button", { name: "Go to sign in" }).click();
  await hers.getByLabel("Username").fill("lena");
  await hers.getByLabel("Password", { exact: true }).fill("a-long-second-password");
  await hers.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(hers.getByRole("navigation", { name: "Main" })).toBeVisible();
  await lena.getByRole("button", { name: "Actions for Lena" }).click();
  await page.getByRole("menuitem", { name: "Delete user" }).click();
  await page.getByRole("dialog", { name: "Delete this user?" }).getByRole("button", { name: "Delete user" }).click();
  await expect(page.getByRole("status").getByText("User deleted")).toBeVisible();
  await expect(lena).toHaveCount(0);
  await hers.reload();
  await expect(hers.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
  await lenaContext.close();

  const techContext = await browser.newContext({ baseURL });
  const tech = await techContext.newPage();
  await tech.goto(link);
  await expect(tech.getByText("You sign in here with the username aisha.")).toBeVisible();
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
  await expect(dialog.locator("dd").filter({ hasText: "Send files" })).toHaveCount(1);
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
  await page.getByRole("radio", { name: "Midnight" }).check();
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
  await page.getByRole("radio", { name: "Daylight" }).check();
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

  // ---- email: what is typed is checked, the password never comes back, and an empty server turns it off
  const email = page.getByRole("region", { name: "Email" });
  // Every field is there before anything is typed.
  for (const name of ["Encryption", "Port", "Username", "Password", "Sender's name", "Sender's address", "Address of this server"]) await expect(email.getByLabel(name)).toBeVisible();
  await email.getByLabel("Mail server (SMTP)").fill("smtp.example.com");
  await expect(email.getByLabel("Address of this server")).toHaveValue(new URL(page.url()).origin);
  await email.getByLabel("Encryption").selectOption({ label: "TLS from the start" });
  await expect(email.getByLabel("Port")).toHaveValue("465");
  await email.getByLabel("Username").fill("remvanta");
  await email.getByLabel("Password").fill("not-a-real-one");
  await email.getByLabel("Sender's address").fill("nobody");
  await email.getByRole("button", { name: "Save" }).click();
  await expect(email.getByText("Use an address, or a name and an address")).toBeVisible();
  await email.getByLabel("Sender's address").fill("remvanta@example.com");
  await email.getByLabel("Sender's name").fill("Remvanta");
  await email.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").getByText("Email saved")).toBeVisible();
  await expect(email.getByLabel("Password")).toHaveValue("");
  await expect(email.getByText("One is stored. Type a new one to replace it.")).toBeVisible();
  await expect(email.getByText("To send a test, add your email address")).toBeVisible();
  await email.scrollIntoViewIfNeeded();
  await shot(page, "24-email");
  expect(((await (await page.request.get("/api/v1/server/info")).json()) as { sends_email: boolean }).sends_email).toBe(true);
  await email.getByLabel("Mail server (SMTP)").fill("");
  await email.getByRole("button", { name: "Save" }).click();
  await expect(email.getByText("Off", { exact: true })).toBeVisible();

  // ---- a backup made by hand appears in the list
  // The first daily one is made a minute after the server's start. Wait for it, so that it does not come in between.
  const kinds = async () => ((await (await page.request.get("/api/v1/backups")).json()) as { items: { kind: string }[] }).items.map((b) => b.kind).join();
  await expect.poll(kinds, { timeout: 90_000 }).toBe("auto");
  const backups = page.getByRole("region", { name: "Backups" });
  await backups.getByRole("button", { name: "Back up now" }).click();
  await expect(backups.getByRole("row").filter({ hasText: "By hand" })).toHaveCount(1);
  await expect(backups.getByRole("row").filter({ hasText: /remvanta-manual-\d{8}-\d{6}\.tar/ })).toBeVisible();
  await shot(page, "11-settings");
  // ---- several can be deleted at once
  for (const count of [2, 3]) {
    await page.waitForTimeout(1100); // the name of the file has the second in it
    await backups.getByRole("button", { name: "Back up now" }).click();
    await expect(backups.getByRole("row").filter({ hasText: "By hand" })).toHaveCount(count);
  }
  await backups.getByRole("checkbox", { name: /^Select remvanta-manual-/ }).first().check();
  await backups.getByRole("checkbox", { name: /^Select remvanta-manual-/ }).nth(1).check();
  await expect(backups.getByText("2 of 4 selected")).toBeVisible();
  await backups.scrollIntoViewIfNeeded();
  await shot(page, "28-backups");
  // On a phone each one is a card, and every button is on the screen.
  const wide = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await backups.getByRole("button", { name: /^Delete remvanta-manual-/ }).first().click({ trial: true });
  await expect(page.getByRole("navigation", { name: "Main" })).not.toBeInViewport();
  await page.setViewportSize(wide);
  await backups.getByRole("button", { name: "Delete selected" }).click();
  dialog = page.getByRole("dialog", { name: "Delete 2 backups?" });
  await dialog.getByRole("button", { name: "Delete 2 backups" }).click();
  await expect(page.getByRole("status").getByText("2 backups deleted")).toBeVisible();
  await expect(backups.getByRole("row").filter({ hasText: "By hand" })).toHaveCount(1);
  await expect(backups.getByText("selected")).toHaveCount(0);
  // ---- and one alone
  await backups.getByRole("button", { name: /^Delete remvanta-manual-/ }).click();
  await page.getByRole("dialog", { name: "Delete this backup?" }).getByRole("button", { name: "Delete backup" }).click();
  await expect(backups.getByRole("row").filter({ hasText: "By hand" })).toHaveCount(0);
  await backups.getByRole("checkbox", { name: "Select all backups" }).check();
  await backups.getByRole("button", { name: "Delete selected" }).click();
  dialog = page.getByRole("dialog", { name: "Delete this backup?" });
  await expect(dialog).toContainText("It is the only backup on this server.");
  await dialog.getByRole("button", { name: "Delete backup" }).click();
  await expect(page.getByRole("status").getByText("Backup deleted")).toBeVisible();
  await expect(backups.getByText("No backups yet")).toBeVisible();

  // ---- one button allows full control, for the one policy that lacks something
  await page.goto("/readiness");
  await expect(page.getByText('The policy "Support" does not allow: sending files, looking through its files, sound and connecting with nobody there.')).toBeVisible();
  await page.getByRole("button", { name: "Allow full control of your computers" }).click();
  dialog = page.getByRole("dialog", { name: "Allow full control of your computers" });
  await expect(dialog).toContainText('This changes the policy "Support" and nothing else.');
  await expect(dialog).toContainText("that switch is on the computer itself");
  await dialog.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(page.getByRole("button", { name: "Allow full control of your computers" })).toHaveCount(0);
  await expect(about("Mac mini").getByText("Ready", { exact: true })).toBeVisible();
  const support = ((await (await page.request.get("/api/v1/policies")).json()) as { items: { name: string; unattended_allowed: boolean; allowed_capabilities: string[]; max_session_seconds: number }[] }).items.find((p) => p.name === "Support")!;
  expect([support.unattended_allowed, support.max_session_seconds]).toEqual([true, 120 * 60]);
  expect([...support.allowed_capabilities].sort()).toEqual(["audio", "browse", "clipboard", "control", "files", "view"]);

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

  // ---- a risky change after the proof of identity has gone stale asks for a new one first.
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
  await page.getByRole("button", { name: "Allow" }).click();
  dialog = page.getByRole("dialog", { name: "Confirm it is you" });
  await dialog.getByLabel("Code from your authenticator app").fill("000000");
  await dialog.getByRole("button", { name: "Confirm" }).click();
  await expect(dialog.getByRole("alert")).toBeVisible();
  // The passkey does it with one press. That a code does it too is part of control.spec.ts.
  await dialog.getByRole("button", { name: "Use a passkey" }).click();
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

  // ---- sign out, and back in with the passkey alone
  await page.goto("/account");
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await page.getByRole("button", { name: "Use a passkey" }).click();
  await expect(page.getByRole("heading", { name: "Account", level: 1 })).toBeVisible();
  await expect(page.getByRole("region", { name: "Passkeys" }).getByRole("listitem").filter({ hasText: "Test key" })).toContainText("Last used");
  const apps = page.getByRole("region", { name: "Signed-in apps" });
  await expect(apps.getByRole("listitem")).toContainText("Test Mac");
  // ---- a name and a picture, shown wherever this person is
  const profile = page.getByRole("region", { name: "Profile" });
  await profile.getByLabel("First name").fill("Sara");
  await profile.getByLabel("Last name").fill("Haddad");
  await profile.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").getByText("Profile saved")).toBeVisible();
  await expect(page.locator(".account-name")).toHaveText("Sara Haddad");
  await expect(page.locator(".account-link .avatar")).toHaveText("SH");
  await shot(page, "25-profile");
  await profile.locator("input[type=file]").setInputFiles({ name: "me.png", mimeType: "image/png", buffer: await page.screenshot() });
  await expect(page.getByRole("status").getByText("Picture saved")).toBeVisible();
  const small = page.locator(".account-link img.avatar");
  await expect.poll(() => small.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(256);
  await profile.getByRole("button", { name: "Remove picture" }).click();
  await expect(small).toHaveCount(0);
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

  // ---- an owner who lost everything: a link from the server's own command, good once
  const printed = execSync(resetOwner, { encoding: "utf8" });
  const token = printed.match(/\/reset#([\w-]+)/)?.[1];
  expect(token).toBeTruthy();
  const lost = await browser.newContext({ baseURL });
  const back = await lost.newPage();
  await back.goto(`/reset#${token}`);
  await expect(back.getByRole("heading", { name: "Set a new password" })).toBeVisible();
  expect(back.url()).not.toContain("#");
  await back.getByLabel("New password", { exact: true }).fill("a-long-password-made-anew");
  await back.getByLabel("New password again").fill("a-long-password-made-anew");
  await back.getByRole("button", { name: "Set password" }).click();
  await expect(back.getByRole("heading", { name: "Your password is set" })).toBeVisible();
  // Every sign-in of that owner is over, and the link is spent.
  await page.goto("/devices");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  const spent = await back.request.post("/api/v1/owner-reset", { headers: { Origin: baseURL }, data: { token, password: "one-more-long-password" } });
  expect(spent.status()).toBe(400);
  // The authenticator of before is gone too: a new one is set up. The computers are still there.
  await back.getByRole("button", { name: "Go to sign in" }).click();
  await back.getByLabel("Username or email").fill("admin");
  await back.getByLabel("Password").fill("a-long-password-made-anew");
  await back.getByRole("button", { name: "Sign in" }).click();
  await expect(back.getByRole("heading", { name: "Set up two-step sign-in" })).toBeVisible();
  const newSecret = (await back.locator(".secret .value").textContent())!;
  expect(newSecret).not.toBe(secret);
  await back.getByLabel("Code from your authenticator app").fill(totp(newSecret));
  await back.getByRole("button", { name: "Turn on two-step sign-in" }).click();
  await back.getByLabel("I have saved these codes").check();
  await back.getByRole("button", { name: "Continue to the console" }).click();
  await back.goto("/devices");
  await expect(back.getByRole("row").filter({ hasText: "Office PC" })).toBeVisible();
  await lost.close();

  await techContext.close();
  // The strict content policy must not have blocked anything, and nothing may have thrown.
  expect(problems).toEqual([]);
});
