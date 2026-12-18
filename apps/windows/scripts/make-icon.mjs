// Renders the Windows icon (Assets/remvanta.ico) from the brand mark (Website/favicon.svg),
// unchanged, at the sizes Windows asks for. An .ico file is a small table followed by PNGs.
// Run from apps/console (it has Playwright):  node ../windows/scripts/make-icon.mjs
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(resolve(process.cwd(), "package.json"));
const { chromium } = require("@playwright/test");
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const svg = readFileSync(resolve(root, "Website/favicon.svg"), "utf8");

const browser = await chromium.launch();
const images = [];
for (const size of [16, 20, 24, 32, 40, 48, 64, 256]) {
  const page = await browser.newPage({ viewport: { width: size, height: size } });
  await page.setContent(`<body style="margin:0;width:${size}px;height:${size}px;background:transparent">
    ${svg.replace("<svg ", '<svg width="100%" height="100%" style="display:block" ')}</body>`);
  images.push({ size, png: await page.screenshot({ omitBackground: true }) });
  await page.close();
}
await browser.close();

const header = Buffer.alloc(6 + 16 * images.length);
header.writeUInt16LE(0, 0); // reserved
header.writeUInt16LE(1, 2); // type: icon
header.writeUInt16LE(images.length, 4);
let offset = header.length;
images.forEach(({ size, png }, index) => {
  const entry = 6 + 16 * index;
  header.writeUInt8(size === 256 ? 0 : size, entry); // width, 0 means 256
  header.writeUInt8(size === 256 ? 0 : size, entry + 1); // height
  header.writeUInt8(0, entry + 2); // no palette
  header.writeUInt8(0, entry + 3); // reserved
  header.writeUInt16LE(1, entry + 4); // colour planes
  header.writeUInt16LE(32, entry + 6); // bits per pixel
  header.writeUInt32LE(png.length, entry + 8);
  header.writeUInt32LE(offset, entry + 12);
  offset += png.length;
});
const out = resolve(root, "apps/windows/Remvanta/Assets/remvanta.ico");
writeFileSync(out, Buffer.concat([header, ...images.map((image) => image.png)]));
console.log(`wrote ${images.length} sizes to ${out}`);
