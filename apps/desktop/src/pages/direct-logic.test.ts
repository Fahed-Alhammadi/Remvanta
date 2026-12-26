import { describe, expect, it } from "vitest";
import type { Known } from "../core";
import { directCommand, directError, failedText, foundText, openFor, passwordProblem, reachText, recentText, suggestPassword, usedText } from "./direct-logic";

const saved = (address: string, device_id = "a"): Known => ({ device_id, name: "Office PC", platform: "windows", address, last_used: 0 });
const failed = (code: string, wait = 0) => failedText({ address: "192.168.1.20", device_id: null, code, wait });

describe("the password", () => {
  it("is suggested from characters nobody mixes up, new each time", () => {
    const random = (n: number) => crypto.getRandomValues(new Uint8Array(n));
    const one = suggestPassword(random);
    expect(one).toMatch(/^[a-km-np-z2-9]{4}(-[a-km-np-z2-9]{4}){3}$/);
    expect(suggestPassword(random)).not.toBe(one);
    expect(passwordProblem(one)).toBe("");
  });

  it("uses every character equally often", () => {
    // A byte that would make some characters more likely is thrown away.
    const bytes = [255, 254, ...Array.from({ length: 40 }, () => 0)];
    let at = 0;
    expect(suggestPassword((n) => Uint8Array.from({ length: n }, () => bytes[at++] ?? 0))).toBe("aaaa-aaaa-aaaa-aaaa");
  });

  it("needs ten characters", () => {
    expect(passwordProblem("123456789")).toContain("10 characters");
    expect(passwordProblem("1234567890")).toContain("letters");
    expect(passwordProblem("aaaaaaaaaaaa")).toContain("easy to guess");
    expect(passwordProblem("meadow-lamp-river")).toBe("");
  });
});

describe("a typed address", () => {
  it("is found among the saved computers, with or without the usual port", () => {
    const list = [saved("192.168.1.20"), saved("192.168.1.30:5000", "b"), saved("Office-PC:47820", "c")];
    expect(openFor(" 192.168.1.20 ", list)?.device_id).toBe("a");
    expect(openFor("192.168.1.20:47820", list)?.device_id).toBe("a");
    expect(openFor("192.168.1.30:5000", list)?.device_id).toBe("b");
    expect(openFor("192.168.1.30", list)).toBeNull();
    expect(openFor("office-pc", list)?.device_id).toBe("c");
    expect(openFor("192.168.1.99", list)).toBeNull();
  });

  it("opens a saved computer without a password", () => {
    expect(directCommand("192.168.1.20", saved("192.168.1.20"), "", true)).toEqual({ cmd: "direct_open", device_id: "a", capabilities: ["view", "control", "clipboard", "files", "audio"] });
    expect(directCommand(" 192.168.1.20 ", null, "secret word", false)).toEqual({ cmd: "direct_connect", address: "192.168.1.20", password: "secret word", capabilities: ["view"] });
  });
});

describe("a connection that did not come about", () => {
  it("asks for the password only where one helps", () => {
    const asking = ["bad_address", "not_own_network", "no_answer", "older", "newer", "wrong_password", "too_many", "not_known", "busy", "changed", "broken"].filter((code) => failed(code).askPassword);
    expect(asking).toEqual(["wrong_password", "not_known"]);
  });

  it("says what to do", () => {
    expect(failed("no_answer").text).toContain("Direct connections");
    expect(failed("not_own_network").text).toContain("VPN");
    expect(failed("too_many", 890).text).toContain("15 minutes");
    expect(failed("too_many", 40).text).toContain("1 minute.");
    expect(failed("changed").text).toContain("not the computer");
    expect(failed("older").text).toContain("on the other computer");
    expect(failed("newer").text).toContain("on this computer");
    expect(failed("something_new").text).not.toBe("");
  });
});

describe("computers found on the network", () => {
  it("says why the list is empty, and nothing when it is not", () => {
    expect(foundText(null)).toContain("Looking");
    expect(foundText({ items: [], problem: "looking" })).toContain("Looking");
    expect(foundText({ items: [], problem: "" })).toContain("Direct connections");
    expect(foundText({ items: [], problem: "no_network" })).toContain("no network");
    expect(foundText({ items: [], problem: "not_allowed" })).toContain("Local Network");
    expect(foundText({ items: [{ device_id: "a", name: "Office PC", platform: "windows", address: "192.168.1.20" }], problem: "no_network" })).toBe("");
  });
});

describe("the far computer's page", () => {
  it("shows only what went wrong with direct connections", () => {
    expect(directError({ code: "PASSWORD_NOT_SET", message: "No.", session_id: "" })).toBe("No.");
    expect(directError({ code: "SIGNED_OUT", message: "Sign in first.", session_id: "" })).toBe("");
    expect(directError(null)).toBe("");
  });

  it("says why it cannot be reached", () => {
    expect(reachText({ possible: "wayland", enabled: false, listening: false, problem: "", port: 47820 })).toContain("Wayland");
    expect(reachText({ possible: "", enabled: true, listening: false, problem: "port_taken", port: 5000 })).toContain("5000");
    expect(reachText({ possible: "", enabled: true, listening: true, problem: "", port: 47820 })).toBe("");
    expect(reachText({ possible: "", enabled: false, listening: false, problem: "", port: 47820 })).toBe("");
  });

  it("tells when a computer was here and what came of it", () => {
    const now = new Date(2026, 11, 22, 15, 0).getTime();
    expect(usedText(new Date(2026, 11, 22, 14, 10).getTime() / 1000, now)).toMatch(/^today at /);
    expect(usedText(new Date(2026, 11, 20, 14, 10).getTime() / 1000, now)).toMatch(/20/);
    expect(recentText({ at: 0, name: "Laptop", address: "192.168.1.9", seconds: 125, result: "connected" })).toBe("Laptop, 192.168.1.9, 2 minutes");
    expect(recentText({ at: 0, name: "", address: "192.168.1.9", seconds: 0, result: "wrong_password" })).toBe("Wrong password from 192.168.1.9");
    expect(recentText({ at: 0, name: "", address: "192.168.1.9", seconds: 0, result: "too_many" })).toBe("Refused after too many wrong passwords: 192.168.1.9");
    expect(recentText({ at: 0, name: "Laptop", address: "192.168.1.9", seconds: 0, result: "busy" })).toBe("Refused, somebody was connected: Laptop, 192.168.1.9");
    expect(recentText({ at: 0, name: "", address: "192.168.1.9", seconds: 0, result: "not_known" })).toBe("Refused, not on the list: 192.168.1.9");
  });
});
