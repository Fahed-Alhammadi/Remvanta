// Uses the files of a real PC from a real browser, for tests that have such a PC. It prints what it saw,
// one thing a line; the script that starts it compares.
//
//   URL=http://localhost:8080 OWNER=/w/owner.json PASSWORD=... PC="PC in the den" DENIED="/root|/etc/ssl/private" INTO=/etc node files-in-browser.mjs
//
// OWNER is the state file of remvanta-testowner. DENIED: folders the person there may not open. INTO: a folder
// they may not write to. A Windows PC: "C:\\Windows\\System32\\config" and so on. Needs the package `playwright` next to it.
import { createHmac } from "node:crypto";
import { readFileSync } from "node:fs";
import { chromium } from "playwright";

const { URL: baseURL, OWNER, PASSWORD, PC, DENIED = "", INTO = "" } = process.env;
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
await page.getByLabel("Code from your authenticator app").fill(await code());
await page.getByRole("button", { name: "Verify" }).click();
const connect = page.getByRole("row").filter({ hasText: PC }).filter({ hasNotText: "App only" }).getByRole("link", { name: "Connect" });
const [screen] = await Promise.all([page.waitForEvent("popup"), connect.click()]);
await screen.getByRole("button", { name: "Get files" }).click({ timeout: 60000 });
const files = screen.getByRole("region", { name: "Files" });
const banner = files.locator(".banner");
const path = files.locator(".files-path bdi");
await path.or(banner).first().waitFor({ timeout: 30000 });
if (await banner.count()) {
  console.log("shut");
  console.error(await banner.textContent());
} else {
  console.log(`home ${await path.textContent()}`);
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
    await files.locator(".filters").getByRole("button", { name: top, exact: true }).click();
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
await screen.getByRole("button", { name: "Disconnect" }).click();
await browser.close();
