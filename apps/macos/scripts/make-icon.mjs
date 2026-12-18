// Renders the app icon from the brand mark (Website/favicon.svg), unchanged, onto the
// macOS icon grid: the mark's own rounded square at 824 of 1024, centred, on transparency.
// Run from apps/console (it has Playwright):  node ../macos/scripts/make-icon.mjs
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(resolve(process.cwd(), "package.json"));
const { chromium } = require("@playwright/test");
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const out = resolve(root, "apps/macos/Remvanta/Assets.xcassets/AppIcon.appiconset");
const svg = readFileSync(resolve(root, "Website/favicon.svg"), "utf8");
mkdirSync(out, { recursive: true });

const browser = await chromium.launch();
const images = [];
for (const [points, scale] of [[16, 1], [16, 2], [32, 1], [32, 2], [128, 1], [128, 2], [256, 1], [256, 2], [512, 1], [512, 2]]) {
  const size = points * scale;
  const page = await browser.newPage({ viewport: { width: size, height: size } });
  const inner = Math.round(size * 824 / 1024);
  await page.setContent(`<body style="margin:0;display:grid;place-items:center;width:${size}px;height:${size}px;background:transparent">
    <div style="width:${inner}px;height:${inner}px">${svg.replace("<svg ", '<svg width="100%" height="100%" ')}</div></body>`);
  const name = `icon_${points}x${points}${scale === 2 ? "@2x" : ""}.png`;
  writeFileSync(resolve(out, name), await page.screenshot({ omitBackground: true }));
  images.push({ filename: name, idiom: "mac", scale: `${scale}x`, size: `${points}x${points}` });
  await page.close();
}
await browser.close();
writeFileSync(resolve(out, "Contents.json"), JSON.stringify({ images, info: { author: "xcode", version: 1 } }, null, 2) + "\n");
console.log(`wrote ${images.length} icons to ${out}`);
