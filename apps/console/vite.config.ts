import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// In development the console runs on Vite's port and sends API calls to a server on 8080.
// The browser still sees one origin, so cookies and the origin check behave as in production.
const server = process.env.REMVANTA_DEV_SERVER ?? "http://127.0.0.1:8080";

export default defineConfig({
  plugins: [react()],
  server: { proxy: { "/api": server, "/ws": { target: server, ws: true } } },
  build: { target: "es2023", sourcemap: false, assetsInlineLimit: 0 },
  test: { include: ["src/**/*.test.{ts,tsx}"], environment: "node" },
});
