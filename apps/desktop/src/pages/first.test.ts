import { describe, expect, it } from "vitest";
import { firstCommand } from "./first-logic";

describe("what the first page sends", () => {
  it("adds this computer when the text is the console's line", () => {
    expect(firstCommand("  http://192.168.1.7:8080#ABCD-EFGH  ", true)).toEqual({ cmd: "join", line: "http://192.168.1.7:8080#ABCD-EFGH", name: "", unattended: true });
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
