import { describe, expect, it } from "vitest";
import { permissionRows } from "./thiscomputer-logic";

describe("what this computer still needs from its system to be shared", () => {
  it("lists both permissions on a Mac, with what is missing first to act on", () => {
    const rows = permissionRows({ system: "macos", screen: "denied", control: "granted" });
    expect(rows).toEqual([
      { name: "screen", title: "Screen recording", allowed: false, why: "Without it people who connect see a black screen." },
      { name: "control", title: "Accessibility", allowed: true, why: "Without it people who connect can look but not use the mouse and keyboard." },
    ]);
  });
  it("says nothing on a system that asks for nothing", () => {
    expect(permissionRows({ system: "windows", screen: "granted", control: "granted" })).toEqual([]);
    expect(permissionRows({ system: "linux", screen: "unknown", control: "granted" })).toEqual([]);
  });
  it("shows what is refused on any system", () => {
    expect(permissionRows({ system: "linux", screen: "granted", control: "denied" }).map((row) => row.name)).toEqual(["control"]);
  });
});
