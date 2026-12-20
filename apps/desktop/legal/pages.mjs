// Prints the licenses of the JavaScript packages built into the app's pages (not the build
// tools). Run in apps/desktop after `pnpm install`: node legal/pages.mjs
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const listed = JSON.parse(execFileSync("pnpm", ["licenses", "list", "--prod", "--json"], { encoding: "utf8", shell: process.platform === "win32" }));
const packages = Object.entries(listed).flatMap(([license, items]) => items.map((item) => ({ ...item, license })));
packages.sort((a, b) => a.name.localeCompare(b.name));
if (packages.length === 0) throw new Error("no packages were listed");
const line = "-".repeat(80);
for (const item of packages) {
  const folder = item.paths?.[0] ?? item.path;
  // Some packages carry one file per license they offer: all of them are printed.
  const files = folder && existsSync(folder) ? readdirSync(folder).filter((name) => /^(licen[sc]e|copying)/i.test(name)).sort() : [];
  if (files.length === 0) throw new Error(`${item.name}: no license file in ${folder}`);
  const versions = (item.versions ?? [item.version]).join(", ");
  process.stdout.write(`${line}\n${item.name} ${versions} (${item.license})${item.homepage ? `, ${item.homepage}` : ""}\n\n${files.map((file) => readFileSync(join(folder, file), "utf8").trim()).join("\n\n")}\n\n`);
}
