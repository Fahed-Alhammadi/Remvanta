import { describe, expect, it } from "vitest";
import { firstCommand, firstTexts } from "./first-logic";

describe("what the first page sends", () => {
  it("asks the server to add this computer", () => {
    expect(firstCommand("  https://remote.example.com ", true, false)).toEqual({ cmd: "ask_to_join", server: "https://remote.example.com", name: "", unattended: true });
  });

  it("passes on that the person unticked connecting when nobody is here", () => {
    expect(firstCommand("remote.example.com", false, false)).toMatchObject({ cmd: "ask_to_join", unattended: false });
  });

  it("only chooses the server where the service shares this PC", () => {
    expect(firstCommand("https://remote.example.com", true, true)).toEqual({ cmd: "set_server", url: "https://remote.example.com" });
  });

  it("sends nothing for an empty field", () => {
    expect(firstCommand("   ", true, false)).toBeNull();
  });
});

describe("firstTexts", () => {
  it("asks only for the server's address", () => {
    const texts = firstTexts(false, "this PC");
    expect(texts.title).toBe("Add this PC to Remvanta");
    expect(texts.switchShown).toBe(true);
    expect(texts.label).toBe("Your server's address");
  });
  it("offers no switch where the system service already makes the PC reachable", () => {
    const texts = firstTexts(true, "this PC");
    expect(texts.title).toBe("Use other computers from this PC");
    expect(texts.switchShown).toBe(false);
    expect(texts.lead).toContain("Remvanta service");
  });
});
