// A picture for the README: the card of the computer that asks to be added, as the web page shows it. Used by
// scripts/e2e-desktop.sh while the app waits, so that the picture of the app and this one show the same code.
//
//   URL=http://remvanta.home:8080 OWNER=/w/owner.json PASSWORD=... FILE=/w/22-accept.png node accept-picture.mjs
import { createHmac } from "node:crypto";
import { readFileSync } from "node:fs";
import { chromium } from "playwright";

const { URL: baseURL, OWNER, PASSWORD, FILE } = process.env;
const owner = JSON.parse(readFileSync(OWNER, "utf8"));
const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const key = Buffer.from([...owner.secret].map((c) => alphabet.indexOf(c).toString(2).padStart(5, "0")).join("").match(/.{8}/g).map((b) => parseInt(b, 2)));
let step = Math.floor(Date.now() / 30000);
while (step <= owner.last_step) { await new Promise((r) => setTimeout(r, 500)); step = Math.floor(Date.now() / 30000); }
const counter = Buffer.alloc(8);
counter.writeBigUInt64BE(BigInt(step));
const mac = createHmac("sha1", key).update(counter).digest();
const code = String((mac.readUInt32BE(mac[19] & 15) & 0x7fffffff) % 1e6).padStart(6, "0");

const browser = await chromium.launch();
const page = await browser.newPage({ baseURL, viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
await page.goto("/devices");
await page.getByLabel("Username or email").fill("admin");
await page.getByLabel("Password").fill(PASSWORD);
await page.getByRole("button", { name: "Sign in" }).click();
await page.getByLabel("Code from your authenticator app").fill(code);
await page.getByRole("button", { name: "Verify" }).click();
await page.getByRole("button", { name: "Add device" }).first().click();
const card = page.getByRole("dialog").locator(".join");
await card.getByTestId("join-code").waitFor({ timeout: 20000 });
await page.evaluate(() => document.fonts.ready);
await page.waitForTimeout(500);
await card.screenshot({ path: FILE });
console.log(step);
await browser.close();
