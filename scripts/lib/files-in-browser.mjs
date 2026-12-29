// Uses the files of a real PC from a real browser, for tests that have such a PC. It prints what it saw,
// one thing a line; the script that starts it compares.
//
//   URL=http://localhost:8080 OWNER=/w/owner.json PASSWORD=... PC="PC in the den" DENIED="/root|/etc/ssl/private" INTO=/etc node files-in-browser.mjs
//
// OWNER is the state file of remvanta-testowner. DENIED: folders the person there may not open. INTO: a folder
// they may not write to. A Windows PC: "C:\\Windows\\System32\\config" and so on. Needs the package `playwright` next to it.
//
// SIGN_IN="name:password": the PC shows its sign-in screen. With "Always through the server" on, the two are typed there, the
// person's desktop appears in the same session, and the files come after that.
//
// STEPS="./windows-in-browser.mjs": with "Always through the server" on, first what that file does with the picture.
import { createHmac } from "node:crypto";
import { readFileSync } from "node:fs";
import { chromium } from "playwright";

const { URL: baseURL, OWNER, PASSWORD, PC, DENIED = "", INTO = "", SIGN_IN = "", STEPS = "" } = process.env;
const owner = JSON.parse(readFileSync(OWNER, "utf8"));
const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const key = Buffer.from([...owner.secret].map((c) => alphabet.indexOf(c).toString(2).padStart(5, "0")).join("").match(/.{8}/g).map((b) => parseInt(b, 2)));
let last = owner.last_step;
async function code() {
  while (Math.floor(Date.now() / 30000) <= last) await new Promise((r) => setTimeout(r, 500));
  last = Math.floor(Date.now() / 30000);
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(last));
  const mac = createHmac("sha1", key).update(counter).digest();
  return String((mac.readUInt32BE(mac[19] & 15) & 0x7fffffff) % 1e6).padStart(6, "0");
}

const browser = await chromium.launch();
const page = await browser.newPage({ baseURL });
await page.goto("/devices");
await page.getByLabel("Username or email").fill("admin");
await page.getByLabel("Password").fill(PASSWORD);
await page.getByRole("button", { name: "Sign in" }).click();
// The server takes each code once, and this file may have run a moment ago and used the one of now.
for (let tries = 1; ; tries++) {
  await page.getByLabel("Code from your authenticator app").fill(await code());
  await page.getByRole("button", { name: "Verify" }).click();
  if (await page.getByRole("heading", { name: "Devices", level: 1 }).waitFor({ timeout: 5000 }).then(() => true, () => false)) break;
  if (tries === 3) throw new Error(`the sign-in failed. The page says: ${(await page.locator("body").innerText()).replace(/\s+/g, " ").slice(0, 400)}`);
}
const connect = page.getByRole("row").filter({ hasText: PC }).filter({ hasNotText: "App only" }).getByRole("link", { name: "Connect" });
const ALONE = Boolean(SIGN_IN || STEPS);
await connect.waitFor({ timeout: 30000 }).catch(async () => {
  throw new Error(`${PC} cannot be connected to. The page says: ${(await page.locator("main").innerText()).replace(/\s+/g, " ").slice(0, 600)}`);
});
if (ALONE) {
  const id = /[0-9a-f-]{36}/.exec(await connect.getAttribute("href"))[0];
  await page.evaluate((id) => localStorage.setItem(`remvanta.always-server.${id}`, "on"), id);
}
const [screen] = await Promise.all([page.waitForEvent("popup"), connect.click()]);
const SERVER = "Through the server (443)";
const way = screen.locator(".session-says").getByText(SERVER);
const canvas = screen.locator("canvas[role=img]");
/** The session that runs now. After a cut the page may begin a new one by itself. */
const session = async () => (await (await page.request.get("/api/v1/sessions?state=CONNECTED")).json()).items.map((s) => s.id).join();
if (ALONE) {
  await canvas.waitFor({ timeout: 60000 });
  await way.waitFor();
}
if (STEPS) {
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await (await import(STEPS)).default({ page, screen, canvas, session });
}
if (SIGN_IN) {
  /** The picture in 32 x 18 squares, and how many of them differ clearly from the one before. */
  const squares = () => canvas.evaluate((c) => {
    const small = new OffscreenCanvas(32, 18).getContext("2d", { willReadFrequently: true });
    small.drawImage(c, 0, 0, 32, 18);
    return [...small.getImageData(0, 0, 32, 18).data].filter((_, i) => i % 4 === 1);
  });
  await page.waitForTimeout(2000);
  const before = await squares();
  const first = await session();
  console.log(`${new Set(before).size > 5 ? "sign-in screen" : "BLANK"} ${await way.textContent()}`);
  await screen.locator(".stage").focus();
  for (const word of SIGN_IN.split(":")) {
    await screen.keyboard.type(word, { delay: 40 });
    await screen.keyboard.press("Enter");
    await page.waitForTimeout(2500);
  }
  // Give it time: the desktop has to start.
  let changed = 0;
  for (let n = 0; n < 60 && changed < 200; n++) {
    await page.waitForTimeout(1000);
    const now = await squares();
    changed = now.filter((v, i) => Math.abs(v - before[i]) > 12).length;
  }
  await page.waitForTimeout(8000);
  console.log(changed < 200 ? `NOT signed in, ${changed} of 576 squares changed` : `desktop in ${first && first === await session() ? "the same session" : "ANOTHER SESSION"}`);
}
await screen.getByRole("button", { name: "Get files" }).click({ timeout: 60000 });
const files = screen.getByRole("region", { name: "Files" });
const banner = files.locator(".banner");
// The folder that is open is the last of its path, and says all of it.
const path = files.locator(".files-crumb.current");
await path.or(banner).first().waitFor({ timeout: 30000 });
if (await banner.count()) {
  console.log("shut");
  console.error(await banner.textContent());
} else {
  console.log(`home ${await path.getAttribute("title")}`);
  const pick = files.locator("input[type=file]:not([data-folder])");
  await pick.setInputFiles([{ name: "from-browser.txt", mimeType: "", buffer: Buffer.from("hello from far") }]);
  await files.getByText("On that computer", { exact: true }).waitFor({ timeout: 20000 });
  const coming = screen.waitForEvent("download");
  await files.getByRole("button", { name: "Download from-browser.txt" }).click();
  console.log(`back ${readFileSync(await (await coming).path(), "utf8")}`);
  /** Goes down to a folder from the top, one click at a time, as a person does. */
  const go = async (folder) => {
    const windows = /^[A-Z]:\\/.test(folder);
    const [top, rest] = windows ? [folder.slice(0, 3), folder.slice(3)] : ["/", folder];
    await files.locator(".files-places").getByRole("button", { name: top, exact: true }).click();
    await page.waitForTimeout(700);
    for (const name of rest.split(windows ? "\\" : "/").filter(Boolean)) {
      await files.locator(".files-list").getByRole("button", { name, exact: true }).click();
      await page.waitForTimeout(700);
    }
  };
  for (const folder of DENIED.split("|").filter(Boolean)) {
    await go(folder);
    console.log(`${await banner.count() ? "denied" : "OPENED"} ${folder}`);
  }
  await go(INTO);
  await pick.setInputFiles([{ name: "should-not-be-here.txt", mimeType: "", buffer: Buffer.from("x") }]);
  await files.locator(".transfer .bad").or(files.getByText("On that computer", { exact: true }).nth(1)).first().waitFor({ timeout: 15000 });
  console.log(`${await files.locator(".transfer .bad").count() ? "denied" : "WRITTEN"} into ${INTO}`);
}
if (ALONE) console.log(`to the end ${await way.count() ? SERVER : "ANOTHER WAY"}`);
await screen.getByRole("button", { name: "Disconnect" }).click();
await browser.close();
