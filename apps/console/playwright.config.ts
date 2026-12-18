import { defineConfig } from "@playwright/test";

// Run through scripts/e2e-console.sh, which starts the server this test talks to.
export default defineConfig({
  testDir: "e2e",
  timeout: 120_000,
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
  },
});
