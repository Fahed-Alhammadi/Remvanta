import { describe, expect, it } from "vitest";
import { pagesFor, usedDirectly } from "./frame-logic";

describe("the pages of the main window", () => {
  it("offers this computer and Settings before the computer is added", () => {
    expect(pagesFor(false, false)).toEqual(["this", "settings"]);
  });

  it("puts the other computers first once it is added", () => {
    expect(pagesFor(true, false)).toEqual(["devices", "this", "settings"]);
  });

  it("offers all of them without a server to someone who uses it that way", () => {
    expect(pagesFor(false, true)).toEqual(["devices", "this", "settings"]);
    expect(pagesFor(true, true)).toEqual(["devices", "this", "settings"]);
  });

  it("knows that way from what was used before", () => {
    const none = { enabled: false, has_password: false, saved: [] };
    expect(usedDirectly(null)).toBe(false);
    expect(usedDirectly(none)).toBe(false);
    expect(usedDirectly({ ...none, enabled: true })).toBe(true);
    expect(usedDirectly({ ...none, saved: [{}] })).toBe(true);
  });
});
