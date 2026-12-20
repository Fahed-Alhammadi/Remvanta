import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The pages of the desktop app. Tauri serves the built files from inside the app.
export default defineConfig({
  plugins: [react()],
  // The console's shared files (icons, input rules) are outside this folder: they take React from here.
  resolve: { alias: [{ find: /^react(\/.*)?$/, replacement: `${fileURLToPath(new URL("./node_modules/react", import.meta.url))}$1` }] },
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2023", sourcemap: false, assetsInlineLimit: 0 },
  test: { include: ["src/**/*.test.{ts,tsx}"], environment: "node" },
});
