import { defineConfig } from "@playwright/test";

// Run through scripts/e2e-console.sh, which starts the server this test talks to.
// Behind a test proxy: its name is this machine, and its certificate comes from an authority
// made for the test, which this browser has no way to know.
const proxyName = process.env.REMVANTA_E2E_PROXY_NAME;

export default defineConfig({
  testDir: "e2e",
  timeout: 300_000,
  expect: { timeout: 15_000 },
  // No single step may hang for the whole test.

  workers: 1,
  retries: 0,
  reporter: [["list"]],
  use: {
    actionTimeout: 15_000,
    baseURL: process.env.REMVANTA_E2E_URL,
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: process.env.REMVANTA_SCREENSHOTS ? 2 : 1,
    colorScheme: "light",
    ...(proxyName ? { ignoreHTTPSErrors: true } : {}),
    // The rule people's browsers have, and a headless one does not: no sound before a click.
    launchOptions: { args: ["--autoplay-policy=document-user-activation-required", ...(proxyName ? [`--host-resolver-rules=MAP ${proxyName} 127.0.0.1`] : [])] },
  },
});
