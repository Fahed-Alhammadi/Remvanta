// Copies the built console into the Go server's source tree, where it is embedded into the
// binary. Only the placeholder file that keeps the folder in git is left alone.
import { cpSync, readdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const from = join(here, "..", "dist");
const to = join(here, "..", "..", "..", "server", "internal", "console", "web");

for (const name of readdirSync(to)) {
  if (name !== ".gitkeep") rmSync(join(to, name), { recursive: true, force: true });
}
cpSync(from, to, { recursive: true });
console.log(`console copied to ${to}`);
