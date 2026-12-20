import { describe, expect, it } from "vitest";
import { pagesFor } from "./frame-logic";

describe("the pages of the main window", () => {
  it("offers this computer and Settings before the computer is added", () => {
    expect(pagesFor(false)).toEqual(["this", "settings"]);
  });

  it("puts the other computers first once it is added", () => {
    expect(pagesFor(true)).toEqual(["devices", "this", "settings"]);
  });
});
