import { describe, expect, it } from "vitest";
import { firstCommand, firstTexts } from "./first-logic";

describe("what the first page sends", () => {
  it("adds this computer when the text is the console's line", () => {
    expect(firstCommand("  http://192.168.1.20:8080#ABCD-EFGH  ", true)).toEqual({ cmd: "join", line: "http://192.168.1.20:8080#ABCD-EFGH", name: "", unattended: true });
  });

  it("passes on that the person unticked connecting when nobody is here", () => {
    expect(firstCommand("https://remote.example.com#ABCD", false)).toMatchObject({ cmd: "join", unattended: false });
  });

  it("only chooses the server when the text is just an address", () => {
    expect(firstCommand("https://remote.example.com", true)).toEqual({ cmd: "set_server", url: "https://remote.example.com" });
  });

  it("sends nothing for an empty field", () => {
    expect(firstCommand("   ", true)).toBeNull();
  });
});

describe("firstTexts", () => {
  it("asks for the console's line on a computer the app itself makes reachable", () => {
    const texts = firstTexts(false, "this PC");
    expect(texts.title).toBe("Add this PC to Remvanta");
    expect(texts.switchShown).toBe(true);
    expect(texts.label).toBe("Line from the console");
  });
  it("asks only for the server where the system service already makes the PC reachable", () => {
    const texts = firstTexts(true, "this PC");
    expect(texts.title).toBe("Use other computers from this PC");
    expect(texts.switchShown).toBe(false);
    expect(texts.label).toBe("Your server's address");
    expect(texts.lead).toContain("Remvanta service");
  });
});
