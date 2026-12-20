import { describe, expect, it } from "vitest";
import { bannerText, extras, from, granted, hostSessions, secondsLeft } from "./host-logic";
import type { Request, Session } from "../core";

const request = (capabilities: string[], platform = "macos"): Request => ({ session_id: "s1", user_name: "Owner", controller_name: "Fahed's MacBook",
  controller_platform: platform, capabilities, expires_at: "2026-12-20T10:02:00Z" });
const session = (over: Partial<Session>): Session => ({ session_id: "s1", role: "host", state: "connected", peer_device_id: null, peer_name: "Fahed's MacBook",
  verification_code: "", trust: "unverified", key_protection: "", capabilities: ["view"], route: "", reason: "", width: 0, height: 0, unattended: false, ...over });

describe("the question window", () => {
  it("offers a tick box only for what was asked beyond seeing the screen", () => {
    expect(extras(request(["view"]))).toEqual([]);
    expect(extras(request(["view", "audio", "control", "files", "clipboard"])).map((e) => e.capability)).toEqual(["control", "clipboard", "files", "audio"]);
  });

  it("allows only the screen unless more is ticked", () => {
    expect(granted(request(["view", "control", "clipboard"]), new Set())).toEqual(["view"]);
    expect(granted(request(["view", "control", "clipboard"]), new Set(["control"]))).toEqual(["view", "control"]);
  });

  it("never allows what was not asked, whatever is ticked", () => {
    expect(granted(request(["view"]), new Set(["control", "files"]))).toEqual(["view"]);
  });

  it("says where the request comes from", () => {
    expect(from(request(["view"]))).toBe("From the device “Fahed's MacBook”");
    expect(from(request(["view"], "browser"))).toBe("From a web browser, “Fahed's MacBook”");
  });

  it("counts down to the end of the request and stops at zero", () => {
    expect(secondsLeft("2026-12-20T10:02:00Z", Date.parse("2026-12-20T10:00:30Z"))).toBe(90);
    expect(secondsLeft("2026-12-20T10:02:00Z", Date.parse("2026-12-20T10:05:00Z"))).toBe(0);
    expect(secondsLeft("", 0)).toBe(0);
  });
});

describe("the banner", () => {
  it("lists only sessions in which this computer is seen and that have not ended", () => {
    const all = { a: session({ session_id: "a" }), b: session({ session_id: "b", role: "controller" }), c: session({ session_id: "c", state: "ended" }),
      d: session({ session_id: "d", state: "requested" }) };
    expect(hostSessions(all).map((s) => s.session_id)).toEqual(["a"]);
  });

  it("says who is connected and whether they control", () => {
    expect(bannerText([session({})])).toBe("Fahed's MacBook is viewing this computer");
    expect(bannerText([session({ capabilities: ["view", "control"] })])).toBe("Fahed's MacBook is controlling this computer");
    expect(bannerText([session({ state: "connecting" })])).toBe("Fahed's MacBook is connecting");
    expect(bannerText([session({ state: "reconnecting" })])).toBe("Fahed's MacBook is reconnecting");
    expect(bannerText([session({ peer_name: "" })])).toBe("Someone is viewing this computer");
  });

  it("counts them when there are several", () => {
    expect(bannerText([session({}), session({ session_id: "s2", peer_name: "Chrome on Mac" })])).toBe("2 people are connected to this computer");
  });
});
