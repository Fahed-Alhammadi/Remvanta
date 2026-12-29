import { defineConfig } from "@playwright/test";

// For tunnel.spec.ts and moves.spec.ts, through scripts/e2e-tunnel.sh. The certificate of the proxy
// comes from an authority made for the test, which the browser has no way to know.
const chrome = process.env.REMVANTA_E2E_BROWSER !== "firefox";

export default defineConfig({
  testDir: ".",
  timeout: 300_000,
  expect: { timeout: 15_000 },
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  outputDir: "/tmp/results",
  use: {
    actionTimeout: 15_000,
    baseURL: process.env.REMVANTA_E2E_URL,
    viewport: { width: 1440, height: 900 },
    ignoreHTTPSErrors: true,
    ...(chrome
      // The rule people's browsers have, and a headless one does not: no sound before a click.
      ? { channel: "chrome", launchOptions: { args: ["--autoplay-policy=document-user-activation-required"] } }
      // Firefox asks a person before a page may read the clipboard, and has no permission for it to give.
      : { browserName: "firefox" as const, launchOptions: { firefoxUserPrefs: { "dom.events.testing.asyncClipboard": true } } }),
  },
});
