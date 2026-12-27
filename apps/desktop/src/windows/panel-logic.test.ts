import { describe, expect, it } from "vitest";
import type { Standing } from "../bridge";
import type { Session, Update } from "../core";
import { panelUpdate, panelView } from "./panel-logic";

const standing = (over: Partial<Standing> = {}): Standing => ({
  kind: "connected", name: "Den PC", server: "https://remote.example.com", by_service: false, online: true, access: true, files: true, after_restart: "signed_in",
  asking: null, problem: "", not_told: false, connected: [], service_version: "", verification_code: "AAAA-BBBB", can_have_service: false, no_service_why: "", busy: "", ...over,
});
const session = { session_id: "s", role: "host", state: "connected", peer_name: "Sara", capabilities: ["view"] } as unknown as Session;
const view = (over: Partial<Standing> = {}, sessions: Record<string, Session> = {}) => panelView(standing(over), null, sessions, "this PC");

describe("the panel", () => {
  it("says how the computer stands and offers its switches", () => {
    expect(view()).toMatchObject({ tone: "good", title: "This PC is connected", lead: "To remote.example.com. It can be used with nobody here." });
    expect(view().buttons.map((b) => [b.label, b.on])).toEqual([["Web page", undefined], ["Access on", true], ["Files on", true], ["Code", undefined]]);
    expect(view({ access: false, files: null }).buttons.map((b) => b.label)).toEqual(["Web page", "Access off", "Code"]);
    expect(view({ access: false }).lead).toContain("asked here first");
  });
  it("names who is connected, and stops only what this app can stop", () => {
    expect(view({ connected: ["Sara"] }, { s: session })).toMatchObject({ tone: "used", people: ["Sara"], stop: true, how: "" });
    const service = view({ connected: ["Sara"], by_service: true }, { s: session });
    expect(service.stop).toBe(false);
    expect(service.how).toContain("bar at the top");
  });
  it("still names them, with Stop, while the server is away", () => {
    expect(view({ kind: "not_connected", connected: ["Sara"] }, { s: session })).toMatchObject({ title: "Not connected", people: ["Sara"], stop: true });
    expect(view({ kind: "asking", connected: ["Sara"] }, { s: session })).toMatchObject({ people: ["Sara"], stop: true });
  });
  it("does not promise what Wayland does not give", () => {
    expect(view({ no_service_why: "wayland" })).toMatchObject({ tone: "warn" });
    expect(view({ no_service_why: "wayland" }).lead).toContain("allow the picture each time");
    expect(panelView(standing(), { system: "linux", screen: "granted", control: "denied" }, {}, "this PC").lead).toContain("only look");
  });
  it("offers no switch where there is nothing to switch", () => {
    for (const kind of ["not_added", "asking", "removed", "service_stopped", "starting"] as const) {
      expect(view({ kind }).buttons.filter((b) => b.what !== "web"), kind).toEqual([]);
      expect(view({ kind }).title, kind).not.toBe("");
    }
    expect(view({ kind: "not_added", server: "" }).buttons).toEqual([]);
    expect(panelView(null, null, {}, "this PC").title).toBe("Starting");
  });
  it("shows the code to compare while the computer waits", () => {
    const asks = view({ kind: "asking", asking: { code: "123 456", server: "https://remote.example.com", confirm: false } as Standing["asking"] });
    expect(asks).toMatchObject({ asking: "123 456" });
    expect(asks.lead).toContain("same code");
  });
  it("says what a Mac does not allow yet", () => {
    const mac = (screen: string, control: string) => panelView(standing(), { system: "macos", screen, control }, {}, "this Mac");
    expect(mac("denied", "granted")).toMatchObject({ tone: "warn" });
    expect(mac("granted", "denied").lead).toContain("only look");
    expect(mac("granted", "granted").tone).toBe("good");
  });
  it("offers a new version once, and not one that did not work", () => {
    const update = (state: string, refused = false) => panelUpdate({ state, version: "9.0.0", refused } as unknown as Update);
    expect(update("ready")).toMatchObject({ button: "Restart", what: "install" });
    expect(update("ready", true)).toBeNull();
    expect(update("manual")).toMatchObject({ what: "download" });
    expect(update("current")).toBeNull();
    expect(update("failed")).toMatchObject({ text: "Version 9.0.0 could not be installed.", what: "settings" });
  });
});
